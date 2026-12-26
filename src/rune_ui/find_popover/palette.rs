//! The ⌘K palette, after OpenCode Desktop's command palette: a dialog
//! centred across the window over the scrim, its top edge fixed so the list
//! grows down under the field. A borderless search row and a hairline, then
//! the results in groups by sidebar item, each row its title with the
//! section or why it's off beside it.
use super::*;

/// The palette's width, or the window less its margins.
const WIDTH: f32 = 560.0;
/// The most the palette grows to, or the window less its margins.
const MAX_HEIGHT: f32 = 440.0;
/// What the palette keeps clear above and below in a short window.
const WINDOW_MARGIN: f32 = 48.0;
/// The search row inside the palette's 6 pt inset (OpenCode's compact row).
const SEARCH_H: f32 = 28.0;
/// A result row, its corners `radius.md` 6 pt inside the 10 pt panel.
const ROW_H: f32 = 32.0;
const ROW_GAP: f32 = 2.0;
const INSET: f32 = 6.0;
/// The list's empty state.
const EMPTY_H: f32 = 120.0;

/// The palette and its scrim.
pub(super) fn view(ui: &Ui, p: Paint, window: Option<[f32; 2]>) -> [El; 2] {
    let [win_w, win_h] = window.unwrap_or([980.0, 760.0]);
    let width = WIDTH.min(win_w - 2.0 * METRICS.gutter).max(0.0);
    let max_h = MAX_HEIGHT.min(win_h - 2.0 * WINDOW_MARGIN).max(0.0);
    let top = ((win_h - max_h) / 2.0).max(WINDOW_MARGIN / 2.0);
    let panel = panel(ui, p, width, max_h);
    controls::modal_sheet_at(p, "find", panel, close, Some(top))
}

fn panel(ui: &Ui, p: Paint, width: f32, max_h: f32) -> El {
    let c = &p.k.c;
    let hits = results(&ui.find);
    let typed = ui.find.field.text.trim().to_owned();
    let selected = ui.find.highlight.index(&ui.find.field.text, hits.len());
    let field = TextInput::new(&ui.find.field)
        .plain()
        .placeholder(tr("Find a setting or lab"))
        .label(tr("Find a setting or lab"))
        .leading_icon(p.k.glyph.search)
        .width(None)
        .height(tune!(p, palette_h, SEARCH_H))
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(selected.map(row_key))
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
    let querying = !typed.is_empty();
    let head = col()
        .key("find-head")
        .w_full()
        .pt(INSET)
        .px(INSET)
        .pb(INSET)
        .gap(INSET)
        .child(field)
        .children(ui.find.blocked.then(|| blocked_note(p).px(INSET)));
    let mut panel = col()
        .key("find-popover")
        .role("dialog")
        .label(tr("Find a setting or lab"))
        .w(width)
        .max_h(max_h)
        .radius(p.k.radius.xl)
        .fill(c.bg_base)
        .border(p.hair, c.border_weak)
        .clip_soft(0.0)
        // Presses inside the panel stay inside.
        .on_press(|_: &mut Ui| {})
        .child(head);
    if querying {
        panel = panel
            .child(rune::rule(p.hair, c.border_weak).key("find-divider"))
            .child(
                popover::fit_scroll(list(p, &hits, &typed, selected))
                    .shrink()
                    .min_h(0.0),
            );
    }
    panel
}

/// The results in groups by sidebar item, in the order of each group's best
/// result; row keys count across the groups, as the arrows do.
fn list(p: Paint, hits: &[&Entry], typed: &str, selected: Option<usize>) -> El {
    let mut list = col()
        .key("find-results")
        .role("listbox")
        .label(tr("Find a setting or lab"))
        .w_full()
        .px(INSET)
        .pb(INSET);
    if hits.is_empty() {
        return list.child(
            col().key("find-empty").w_full().h(EMPTY_H).center().child(
                text(tr("No matching settings or labs"))
                    .font(p.k.ty.ui)
                    .color(p.muted()),
            ),
        );
    }
    let mut areas: Vec<&'static str> = Vec::new();
    for hit in hits {
        if !areas.contains(&hit.area()) {
            areas.push(hit.area());
        }
    }
    for (n, area) in areas.into_iter().enumerate() {
        let mut group = col()
            .key(format!("group-{n}"))
            .role("group")
            .label(area)
            .w_full()
            .gap(ROW_GAP)
            .child(
                row()
                    .key("heading")
                    .h(30.0)
                    .px(8.0)
                    .pt(10.0)
                    .pb(2.0)
                    .center_y()
                    .child(text(area).font(p.k.ty.small).color(p.faint()))
                    .a11y_hidden(),
            );
        // The original ranking decides the order of rows here too, so the
        // arrows move top to bottom.
        for hit in hits.iter().filter(|hit| hit.area() == area) {
            let at = original_index(hits, hit);
            group = group.child(result_row(p, hit, typed, selected == Some(at), at));
        }
        list = list.child(group);
    }
    list
}

/// `hit`'s place in the ranking, which the highlight and Return count in.
fn original_index(hits: &[&Entry], hit: &Entry) -> usize {
    hits.iter()
        .position(|other| std::ptr::eq(*other, hit))
        .unwrap_or(0)
}

fn result_row(p: Paint, hit: &Entry, typed: &str, lit: bool, at: usize) -> El {
    let c = &p.k.c;
    let link = hit.link;
    let glyph = match link {
        Link::Lab(_) => &labs::LABS_ICON,
        Link::Setting(pane, ..) | Link::Pane(pane) => pane.icon(),
    };
    // Labs › New settings window keeps the plain outline icon, lit in the
    // base ink when active.
    let lead = icon(glyph, METRICS.icon)
        .color(match (p.rows_v2, lit) {
            (true, true) => c.text_base,
            (true, false) => c.icon_muted,
            (false, true) => c.icon_accent,
            (false, false) => c.icon_muted,
        })
        .a11y_hidden();
    let detail = hit.detail();
    let spans = rank::highlights(hit.title, typed)
        .into_iter()
        .map(|range| rune::Span::new(range.start, range.end).color(p.accent()))
        .collect::<Vec<_>>();
    let row = row()
        .key(row_key(at))
        .role("option")
        .label(format!("{}, {}", hit.title, hit.path()))
        .checked(lit)
        .w_full()
        .min_h(ROW_H)
        .pl(8.0)
        .pr(INSET)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            reveal(ui, tx, link);
        })
        .child(lead)
        .child(
            text(hit.title)
                .key("label")
                .font(p.row_title())
                .color(p.text())
                .spans(spans)
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        )
        .children(detail.map(|detail| {
            text(detail)
                .key("detail")
                .font(p.k.ty.small)
                .color(p.muted())
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden()
        }));
    if lit { row.fill(c.hover) } else { row }
}
