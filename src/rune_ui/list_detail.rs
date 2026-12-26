//! The reading panes: a searchable source list and a full-height document
//! share one toolbar. The document keeps enough room to read when the
//! window narrows. Row actions take the timestamp's place on hover.

use rune::{Align, El, Icon, col, el, icon, row, text};
use rune_kit::ScrollBar;

use super::Ui;
use super::controls::{DESCRIPTION, METRICS, Paint};

/// The page's edge: where the search field, row fills, and the pane title
/// start, and where the detail's last action ends under the header's.
pub(super) const HANG: f32 = METRICS.edge();
/// A list row's text inset inside its fill: where the search field's icon
/// sits inside the field (the kit's 8 pt padding and the glyph's own 2), so
/// the icon, the group labels, and the rows share one left edge.
pub(super) const ROW_X: f32 = 10.0;
/// How far a list fades as rows slide under the search field.
const LIST_FADE: (f32, f32) = (18.0, 28.0);
/// Gap above a filter rail between the search field and the list.
const RAIL_TOP: f32 = 8.0;
/// Top and bottom list fades when a filter rail sits under the search field.
const RAIL_LIST_FADE: (f32, f32) = (10.0, LIST_FADE.1);
/// The pane bar's thumb: a sleek 4 pt pill at rest and 6 under the pointer,
/// 2 pt in from the scrolling body's right edge.
const PANE_THUMB: f32 = 4.0;
const PANE_THUMB_HOVER: f32 = 6.0;
/// The detail's inset from the divider.
const DETAIL_X: f32 = METRICS.detail_pad;
/// Gap below the view title, shared by settings, lists and their details.
pub(super) const TITLE_GAP: f32 = 10.0;
/// Standard body inset for scroll fades and controls outside the title gap.
pub(super) const BODY_TOP: f32 = 16.0;
/// The search field's height (the kit's `TextInput`). The detail's first row
/// is as tall and starts where the field does, so the field, the title and
/// the title's actions share one centre line across the divider.
pub(super) const BAR_H: f32 = 28.0;
/// A status pill's height. The meta line is as tall with or without one,
/// so the body under it holds still when a recording finishes.
pub(super) const META_H: f32 = super::lists::PILL_H;
/// A quiet header action's height, a step under the pane header's buttons.
pub(super) const QUIET_H: f32 = 24.0;
/// How far a detail's icon actions hang past the control rail, so the last
/// glyph, not its hover fill, ends on it.
const ACTION_HANG: f32 = (QUIET_H - METRICS.icon) / 2.0;

pub(super) static COPY_ICON: &Icon = &rune_theme_opencode::icons::OUTLINE_COPY;
pub(super) static TRASH_ICON: &Icon = &rune_theme_opencode::icons::TRASH;
// Only macOS History's Edit uses it, now Rename is in the meeting's menu.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) static EDIT_ICON: &Icon = &rune_theme_opencode::icons::EDIT;
pub(super) static HISTORY_ICON: &Icon = &rune_theme_opencode::icons::STATUS;
pub(super) static SEARCH_ICON: &Icon = &rune_theme_opencode::icons::MAGNIFYING_GLASS;

/// Narrower than this, the main panel keeps list and detail proportional
/// instead of giving the detail card a hard 360 pt floor that crushes the list.
const NORMAL_SPLIT_PANEL: f32 = 652.0;
/// Narrower than this (e.g. 2× text scaling in an unresized window), the list
/// stacks above the detail so neither column clips.
const STACKED_SPLIT_PANEL: f32 = 380.0;

enum SplitMode {
    Normal,
    Compact { list_w: f32 },
    Stacked { list_h: f32 },
}

fn split_mode(p: Paint) -> SplitMode {
    if p.viewport.0 <= 0.0 {
        return SplitMode::Normal;
    }
    let panel_w = p.viewport.0 - super::sidebar::sidebar_width(p) - 8.0;
    if panel_w >= NORMAL_SPLIT_PANEL {
        SplitMode::Normal
    } else if panel_w >= STACKED_SPLIT_PANEL {
        let list_w = (panel_w * 0.42).round().clamp(160.0, METRICS.list_w);
        SplitMode::Compact { list_w }
    } else {
        let panel_h = (p.viewport.1 - METRICS.header_h - 16.0).max(160.0);
        let list_h = (panel_h * 0.42).round().clamp(110.0, 220.0);
        SplitMode::Stacked { list_h }
    }
}

/// The pane's body, a full-bleed split under the pane header: `list` (a
/// [`list_column`]), a hairline divider, and the detail filling the panel
/// to its right and bottom edges. Stacks vertically when a zoomed viewport
/// is too narrow for two side-by-side columns. Under refined navigation the
/// side-by-side split draws its own full-width `split-top-rule` so the
/// vertical divider meets it cleanly, while empty states stay borderless.
pub(super) fn body(p: Paint, key: &str, list: El, detail: El) -> El {
    let edge = super::controls::page_or_hang(p);
    let inset = tune!(p, detail_pad, DETAIL_X);
    let mode = split_mode(p);
    let draw_top_rule = p.refined && !matches!(&mode, SplitMode::Stacked { .. });
    let detail_card = col()
        .key("detail-card")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .pl(inset)
        .pr(edge)
        .pt(tune!(p, title_gap, super::controls::title_gap(p)))
        .clip_soft(0.0)
        .child(detail);
    let split = match mode {
        SplitMode::Normal => row()
            .key("split")
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(list)
            .child(hairline(p, "split-rule").w(p.hair).h_full())
            .child(detail_card.min_w(inset + METRICS.reading_w + edge)),
        SplitMode::Compact { .. } => row()
            .key("split")
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(list)
            .child(hairline(p, "split-rule").w(p.hair).h_full())
            .child(detail_card.min_w(0.0)),
        SplitMode::Stacked { .. } => col()
            .key("split")
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(list)
            .child(hairline(p, "split-rule").w_full().h(p.hair))
            .child(detail_card.w_full().min_w(0.0)),
    };
    let pane = col().key(key).grow(1.0).shrink().min_h(0.0);
    if draw_top_rule {
        pane.child(
            el().key("split-top-rule")
                .w_full()
                .h(p.hair)
                .fill(p.k.c.border_weak)
                .a11y_hidden(),
        )
        .child(split)
    } else {
        pane.child(split)
    }
}

fn hairline(p: Paint, key: &str) -> El {
    el().key(key).fill(p.k.c.border_weak).a11y_hidden()
}

/// The search field over the scrolling list, both inset alike from the
/// panel's edge and the divider; the list's bar runs down the divider.
pub(super) fn list_column(p: Paint, search: El, scroll_key: &str, list: El) -> El {
    list_column_with_rail(p, search, None, scroll_key, list)
}

/// [`list_column`] with an optional rail tucked between the search field and
/// the scrolling list, aligned to the list column's horizontal inset.
pub(super) fn list_column_with_rail(
    p: Paint,
    search: El,
    rail: Option<El>,
    scroll_key: &str,
    list: El,
) -> El {
    let column = match split_mode(p) {
        SplitMode::Normal => col()
            .key("list-column")
            .w(tune!(p, list_w, METRICS.list_w))
            .shrink()
            .min_w(0.0)
            .h_full(),
        SplitMode::Compact { list_w } => col()
            .key("list-column")
            .w(list_w)
            .shrink()
            .min_w(0.0)
            .h_full(),
        SplitMode::Stacked { list_h } => col()
            .key("list-column")
            .w_full()
            .h(list_h)
            .shrink()
            .min_h(0.0),
    };
    let fades = if rail.is_some() {
        RAIL_LIST_FADE
    } else {
        LIST_FADE
    };
    let edge = super::controls::page_or_hang(p);
    column
        .child(
            col()
                .key("search-row")
                .px(edge)
                .pt(tune!(p, title_gap, super::controls::title_gap(p)))
                .child(search),
        )
        .children(rail.map(|rail| {
            col()
                .key("filter-rail")
                .w_full()
                .min_w(0.0)
                .px(edge)
                .pt(RAIL_TOP)
                .child(rail)
        }))
        .child(super::faded_body(
            p.k,
            scroll_key,
            super::lists::source_list(list).px(edge),
            fades,
        ))
}

/// Notices (errors, the opt-in card) above the body, hung like the cards.
pub(super) fn notices(children: Vec<El>) -> El {
    col()
        .key("notices")
        .px(HANG)
        .pb(16.0)
        .gap(8.0)
        .children(children)
}

/// A group heading inside a list (a task, a day), on the rows' text edge
/// over any leading icons, under the search field's icon.
pub(super) fn group(p: Paint, key: &str, label: &str, first: bool) -> El {
    text(label)
        .key(key)
        .role("heading")
        .level(3)
        .font(p.k.ty.small_medium)
        .color(p.muted())
        .px(tune!(p, list_px, ROW_X))
        .pt(if first { 0.0 } else { 16.0 })
        .pb(6.0)
}

/// A folded section's chevron, pointing at its label.
pub(super) static FOLDED: Icon = Icon {
    name: "hex-fold-closed",
    view: 16.0,
    body: r#"<path d="M6 4l4 4-4 4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
/// An open section's chevron, pointing down at its content.
pub(super) static UNFOLDED: Icon = Icon {
    name: "hex-fold-open",
    view: 16.0,
    body: r#"<path d="M4 6l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// One list row's words: the title over its meta line, and the time (or
/// another short value) on the right, aligned down the list. `hover` takes
/// the time's place while the pointer is over the row.
pub(super) struct Item {
    pub(super) key: String,
    pub(super) title: String,
    pub(super) meta: String,
    /// The meta line's colour when it reports a state (Recording, Failed).
    pub(super) meta_ink: Option<rune::Color>,
    pub(super) time: String,
    pub(super) hover: Vec<El>,
    pub(super) selected: bool,
}

/// Leading icon size and gap, matching settings rows' `METRICS.icon_lead`.
const LEADING_ICON: f32 = METRICS.icon;
const LEADING_GAP: f32 = METRICS.icon_lead - METRICS.icon;

/// One selectable list row with a small faint icon before its title when
/// `leading` is set; assistive technology hears the title alone.
pub(super) fn item_with_icon(
    p: Paint,
    item: Item,
    leading: Option<&'static Icon>,
    select: impl Fn(&mut Ui) + 'static,
) -> El {
    let selected = item.selected;
    let row = item_body(p, item, leading);
    super::lists::source_item(
        super::lists::select_at_once(row, selected, select),
        selected,
    )
}

/// [`item_with_icon`] whose press its pane wires itself, for a list that
/// selects several (History's Shift-, Command-, and drag-selection): `press`
/// gets the finished row, which it draws and gives its gesture.
pub(super) fn item_with_press(p: Paint, item: Item, press: impl Fn(El) -> El) -> El {
    let selected = item.selected;
    super::lists::source_item(press(item_body(p, item, None)), selected)
}

/// One row's box, words, and selected fill, before any press handling.
pub(super) fn item_body(p: Paint, item: Item, leading: Option<&'static Icon>) -> El {
    let c = &p.k.c;
    // A row of the list: its title names it and its meta and time describe
    // it, so their texts stay out of the tree.
    let described = [item.meta.as_str(), item.time.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let time = text(item.time)
        .key("time")
        .font(p.tabular(p.meta()))
        .color(p.muted())
        .align(Align::End)
        .a11y_hidden();
    let end = if item.hover.is_empty() {
        time
    } else {
        row_end(
            p,
            row_actions_width(item.hover.len()),
            time.group_opacity(1.0, 0.0),
            row()
                .key("hover")
                .gap(2.0)
                .center_y()
                .group_opacity(0.0, 1.0)
                .children(item.hover),
        )
    };
    let words = col()
        .key("words")
        .gap(tune!(p, list_gap, 2.0))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            row()
                .key("top")
                .gap(12.0)
                .center_y()
                .child(
                    text(item.title.clone())
                        .key("title")
                        .font(tune!(p, list_font, row_type, p.item_title(item.selected)))
                        .color(p.text())
                        .grow(1.0)
                        .shrink()
                        .truncate()
                        .a11y_hidden(),
                )
                .child(end),
        )
        .child(
            text(item.meta)
                .key("meta")
                .font(p.k.ty.small)
                .color(item.meta_ink.unwrap_or(p.muted()))
                .truncate()
                .a11y_hidden(),
        );
    // The icon in its own column, centred on the title's line,
    // so the title and the lines under it share one left edge.
    let size = tune!(p, list_icon, LEADING_ICON);
    let mut row_el = pickable!(ListRow, row())
        .key(item.key)
        .role("listitem")
        .label(item.title)
        .description(described)
        .min_h(tune!(p, list_h, METRICS.item_h))
        .px(tune!(p, list_px, ROW_X))
        .py(super::lists::list_padding(p))
        .gap(LEADING_GAP)
        .items_start()
        .radius(tune!(p, list_radius, corner, p.k.radius.md))
        .hover(c.hover)
        .hover_group()
        .children(leading.map(|glyph| {
            el().key("leading")
                .w(size)
                .h(p.k.ty.ui_medium.line_px())
                .center()
                .child(
                    icon(glyph, size)
                        .key("leading-icon")
                        .color(if item.selected {
                            c.icon_accent
                        } else {
                            c.icon_muted
                        }),
                )
                .a11y_hidden()
        }))
        .child(words);
    if item.selected {
        row_el = row_el.fill(p.selection());
    }
    row_el
}

/// The card's title block: the title over its meta line, actions at the
/// top right.
pub(super) fn card_header(title: El, meta: Vec<El>, actions: Vec<El>) -> El {
    row()
        .key("detail-header")
        .gap(8.0)
        .items_start()
        .child(
            col()
                .key("title")
                .grow(1.0)
                .shrink()
                .gap(4.0)
                .child(title)
                .child(row().key("meta").gap(8.0).center_y().children(meta)),
        )
        .child(
            row()
                .key("actions")
                .gap(2.0)
                .mt(-2.0)
                .mr(-ACTION_HANG)
                .center_y()
                .children(actions),
        )
}

/// A detail's utility bar: what the item is on the left, its quiet actions
/// on the right. The bar is as tall as the search field and starts where it
/// does, so both sides of the divider share one centre line, and the last
/// action ends on the page's edge, under the pane header's. The title is left to
/// the document under it.
pub(super) fn utility_bar(meta: Vec<El>, actions: Vec<El>) -> El {
    row()
        .key("detail-bar")
        .min_h(BAR_H)
        .gap(12.0)
        .center_y()
        .child(meta_row(meta).grow(1.0).shrink().min_w(0.0))
        .child(
            row()
                .key("actions")
                .gap(2.0)
                .mr(-ACTION_HANG)
                .center_y()
                .children(actions),
        )
}

/// A detail's meta line: a status tag, if any, then the meta words, centred
/// on one line [`META_H`] tall.
pub(super) fn meta_row(meta: Vec<El>) -> El {
    row()
        .key("meta")
        .min_h(META_H)
        .gap(8.0)
        .center_y()
        .children(meta)
}

/// A quiet action in a detail's header: a ghost button whose icon and label
/// rest muted, a step under the title's ink, and take the text colour under
/// the pointer. With no `label` it is the icon alone in a square. `name`
/// says in full what it does: the accessible name, and the tooltip when the
/// label is shorter. `open` is whether the menu it opens is open, for an
/// action that opens one: it holds the pressed look meanwhile.
pub(super) fn quiet_action(
    p: Paint,
    key: &str,
    glyph: &'static Icon,
    label: Option<&str>,
    name: &str,
    open: Option<bool>,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    let hovered = p.text();
    let glyph_ink = if open == Some(true) {
        hovered
    } else {
        p.k.c.icon_muted
    };
    let glyph_size = if label.is_some() { 14.0 } else { METRICS.icon };
    let shown = label.map(str::to_owned);
    let mut button = rune_kit::Button::new(name)
        .variant(rune_kit::ButtonVariant::GhostMuted)
        .label_with(move |font, ink| {
            row()
                .gap(6.0)
                .center_y()
                .child(
                    icon(glyph, glyph_size)
                        .key("icon")
                        .color(glyph_ink)
                        .group_color(hovered),
                )
                .children(shown.map(|label| {
                    text(label)
                        .key("label")
                        .font(font)
                        .color(ink)
                        .group_color(hovered)
                }))
        })
        .on_press(press);
    if let Some(open) = open {
        button = button.expanded(open);
    }
    if label != Some(name) {
        button = button.help(name);
    }
    let button = button
        .build(p.k)
        .h(QUIET_H)
        .radius(p.k.radius.sm)
        .description("")
        .hover_group()
        .key(key);
    if label.is_some() {
        button.px(8.0)
    } else {
        button.px(0.0).w(QUIET_H)
    }
}

/// The detail's heading: the document's title, at its column's whole width.
pub(super) const CARD_HEADING: rune::TextStyle = super::controls::HEADLINE;

/// [`card_title`] at [`CARD_HEADING`], for the meeting's card.
pub(super) fn card_heading(p: Paint, title: &str) -> El {
    text(title)
        .key("detail-title")
        .role("heading")
        .level(2)
        .font(tune!(p, detail_font, view_type, CARD_HEADING))
        .color(tune!(p, detail_ink, heading_color, p.text()))
        .wrap()
}

pub(super) fn card_title(p: Paint, title: &str) -> El {
    text(title)
        .key("detail-title")
        .role("heading")
        .level(2)
        .font(tune!(p, detail_font, view_type, p.display()))
        .color(tune!(p, detail_ink, heading_color, p.text()))
        .wrap()
}

pub(super) fn meta_text(p: Paint, meta: &str) -> El {
    text(meta)
        .key("meta-line")
        .font(DESCRIPTION)
        .color(p.muted())
        .truncate()
}

/// The card's scrolling content under its header, clear of the scroll bar.
pub(super) fn card_scroll(p: Paint, key: &str, content: El) -> El {
    card_scroll_sticky(p, key, content, false)
}

/// A [`card_scroll`] that, with `stick_bottom`, follows content added at
/// its end while scrolled to the bottom.
pub(super) fn card_scroll_sticky(p: Paint, key: &str, content: El, stick_bottom: bool) -> El {
    // The viewport spans the detail's whole width, so its bar runs down the
    // panel's right edge; the content keeps the detail's inset.
    let inset = tune!(p, detail_pad, DETAIL_X);
    let edge = super::controls::page_or_hang(p);
    faded_body_sticky(
        p.k,
        key,
        content.pl(inset).pr(edge),
        LIST_FADE,
        stick_bottom,
    )
    .ml(-inset)
    .mr(-edge)
}

/// Default top and bottom fades for scrolling bodies.
pub(super) const SCROLL_FADE: (f32, f32) = (BODY_TOP, 24.0);
/// A sheet's or a band's scroll body, which starts under its own header or
/// controls rather than the pane header's rule.
pub(super) const SHEET_FADE: (f32, f32) = (4.0, 24.0);

/// A vertically scrolling body whose edges fade out. At rest its content
/// sits clear of the fades, so the first and last borders, rings, and fills
/// are never cut; content needing room beside the edges (bordered cards)
/// pads itself horizontally.
pub(super) fn scroll_body(k: &rune_kit::Kit, key: &str, content: El) -> El {
    faded_body(k, key, content, SCROLL_FADE)
}

/// Settings groups start below a fixed pane header. Keep extra spacing
/// inside the scroller and never fade over the first group at rest.
pub(super) fn settings_body(p: Paint, key: &str, content: El) -> El {
    pane_scroll(p, key, content, SCROLL_FADE)
}

/// Cap each pane's top fade at the gap so the first row stays clear of it.
pub(super) fn pane_scroll(p: Paint, key: &str, content: El, (top, bottom): (f32, f32)) -> El {
    let gap = tune!(p, title_gap, super::controls::title_gap(p));
    let fade = gap.min(top);
    faded_body(p.k, key, content.mt(gap - fade), (fade, bottom)).w_full()
}

/// A [`scroll_body`] with its own top and bottom fades, and a scroll bar to
/// drag while it overflows (#1209).
pub(super) fn faded_body(k: &rune_kit::Kit, key: &str, content: El, fades: (f32, f32)) -> El {
    faded_body_sticky(k, key, content, fades, false)
}

/// The window's faded scroll body (`faded_body`); with `stick_bottom` it
/// keeps its newest content in view while scrolled to the bottom (a recording
/// meeting's transcript).
pub(super) fn faded_body_sticky(
    k: &rune_kit::Kit,
    key: &str,
    content: El,
    (top, bottom): (f32, f32),
    stick_bottom: bool,
) -> El {
    // Both shrink below their content in a fixed-height parent (#906).
    let viewport = col().key(key).grow(1.0).shrink().min_h(0.0);
    let viewport = viewport
        .clip_fade(0.0, top, 0.0, bottom)
        .scroll(super::ScrollSpec { stick_bottom })
        .scroll_margin(top.max(bottom))
        .child(col().key("inset").pt(top).pb(bottom).child(content));
    // The track starts under the top fade, level with the first row, not
    // beside whatever sits above the body (a search field, a header).
    let style = scroll_style(k).track_offset(top, 0.0);
    viewport
        .scroll_bar_styled(style)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
}

/// A vertically scrolling body that hugs its content while it fits and
/// shrinks to scroll when its parent constrains it (such as a modal sheet in
/// a short window). Edges fade only while content is hidden under them, so a
/// short body shows no fade, no extra padding, and no scroll bar.
pub(super) fn fit_scroll_body(k: &rune_kit::Kit, key: &str, content: El) -> El {
    const FADE: f32 = 16.0;
    let viewport = col()
        .key(key)
        .shrink()
        .min_h(0.0)
        .scroll(super::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(FADE)
        .scroll_margin(FADE)
        .child(content);
    viewport
        .scroll_bar_styled(scroll_style(k))
        .shrink()
        .min_h(0.0)
}

/// The bar every scrolling body in a list-and-detail pane draws.
pub(super) fn scroll_style(k: &rune_kit::Kit) -> rune_kit::ScrollBarStyle {
    // Hidden at rest whatever the system preference. It shows while the
    // body scrolls and while the pointer is over the body, so a pointer
    // without a wheel still finds a thumb to drag (#1209).
    rune_kit::ScrollBarStyle::scroll_view(k)
        .thumb(k.c.text_faint)
        .thumb_hover(k.c.text_muted)
        .width(PANE_THUMB)
        .hover_width(PANE_THUMB_HOVER)
}

/// The room a scrolling body leaves for its scroll bar's press strip.
pub(super) fn scroll_gutter(k: &rune_kit::Kit) -> f32 {
    scroll_style(k).strip()
}

/// The right inset a row's hover actions take: the row's own padding already
/// clears the bar, so their right edge stays on the text's edge.
pub(super) fn row_action_inset(p: Paint) -> f32 {
    (scroll_gutter(p.k) - ROW_X).max(0.0)
}

/// How wide a row's hover actions are: a quiet action square each, 2 apart.
pub(super) fn row_actions_width(actions: usize) -> f32 {
    if actions == 0 {
        return 0.0;
    }
    actions as f32 * QUIET_H + (actions - 1) as f32 * 2.0
}

/// A row's right end: its time, and over it the actions that take its place
/// under the pointer. It keeps the actions' width whether or not they show,
/// so a long title trims before them instead of running under them.
pub(super) fn row_end(p: Paint, width: f32, time: El, hover: El) -> El {
    row()
        .key("end")
        .min_w(width)
        .justify_end()
        .child(time)
        .child(hover.pin(None, Some(-5.0), Some(row_action_inset(p)), None))
}

/// A quiet empty state: an icon, a short title, and at most one line.
pub(super) fn empty_state(
    p: Paint,
    key: &str,
    glyph: &'static Icon,
    title: &str,
    hint: Option<&str>,
) -> El {
    let badge = 48.0 + tune!(p, badge_delta, 0.0);
    pickable!(Empty, col())
        .key(key)
        .grow(1.0)
        .shrink()
        .center()
        .gap(4.0 + tune!(p, empty_gap, 0.0))
        .pb(METRICS.section_gap * 2.0)
        .child(
            el().key("badge")
                .size(badge, badge)
                .mb(12.0)
                .radius(tune!(p, badge_radius, corner, p.k.radius.lg))
                .fill(p.k.c.layer_01)
                .center()
                .child(icon(glyph, badge / 2.0).key("icon").color(p.k.c.icon_muted))
                .a11y_hidden(),
        )
        .child(
            text(title)
                .key("title")
                .font(tune!(p, empty_type, view_type, p.title()))
                .color(p.text()),
        )
        .children(hint.map(|hint| {
            text(hint)
                .key("hint")
                .font(DESCRIPTION)
                .color(p.muted())
                .align(Align::Center)
                .wrap()
                .w(METRICS.copy_w + tune!(p, hint_delta, 0.0))
        }))
}

/// Label and value rows separated by hairlines on the text edges. A row may
/// carry more than its value shows, as a tooltip.
pub(super) fn facts(p: Paint, facts: Vec<(&str, String, Option<String>)>) -> El {
    let mut list = col().key("facts");
    for (index, (label, value, help)) in facts.into_iter().enumerate() {
        if index > 0 {
            list = list.child(
                el().key(format!("sep{index}"))
                    .h(p.hair)
                    .fill(p.k.c.border_weak)
                    .a11y_hidden(),
            );
        }
        let mut fact = row()
            .key(format!("fact{index}"))
            .py(8.0)
            .gap(16.0)
            .child(
                text(label)
                    .key("label")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .w(METRICS.fact_label_w),
            )
            .child(
                text(value)
                    .key("value")
                    .font(DESCRIPTION)
                    .color(p.text())
                    .wrap()
                    .grow(1.0)
                    .shrink(),
            );
        if let Some(help) = help {
            fact = fact.help(help);
        }
        list = list.child(fact);
    }
    list
}

/// A small ghost icon button for the card's header.
pub(super) fn ghost_icon(
    p: Paint,
    key: &str,
    glyph: &'static Icon,
    label: &str,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    // One look for every icon action in a list + detail pane.
    quiet_action(p, key, glyph, None, label, None, press)
}

/// A row's hover action: a pointer shortcut, since keys move between rows
/// and the card has the same action.
pub(super) fn row_action(
    p: Paint,
    key: &str,
    glyph: &'static Icon,
    label: &str,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    ghost_icon(p, key, glyph, label, press).focusable(false)
}
