//! The card's list: the rows newest first under Today, Yesterday, and
//! Earlier, each two lines of its words over where it went and when, the
//! first nine numbered for their digit. Only the rows in view (and a little
//! either side) are built, so a deep list opens as fast as a short one, and
//! its scroll bar rests in view, so its length shows before it moves.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use rune::{El, GrowthSpec, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text};
use rune_kit::ScrollBar;

use crate::desktop::i18n::{event_age_at, tr};
use crate::paste::recent::{Entry, Id};
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};
use crate::rune_ui::glass;
use crate::rune_ui::list_detail::{scroll_gutter, scroll_style};
use crate::rune_ui::lists::{Tone, tone_tag};

use super::super::wheel;
use super::{Act, Pixels, Shown, Size};

static PICTURE_ICON: &rune::Icon = &rune_theme_opencode::icons::OUTLINE_PHOTO;

/// The list's scroll.
pub(in crate::rune_ui::paste_picker) const RAIL: &str = "paste-rail";
/// A capture's picture beside its words, the shape of a display.
pub(in crate::rune_ui::paste_picker) const LEAD: (f32, f32) = (40.0, 28.0);
/// The rows the list shows whole at once, under a day's label.
pub(in crate::rune_ui::paste_picker) const ROWS: usize = 5;
/// One line of a row's words, and its two.
const LINE: f32 = 20.0;
const WORDS_H: f32 = 2.0 * LINE;
/// The line under the words: where and when, and a status tag's height.
const META_H: f32 = 18.0;
/// A row's inset above and below its words.
const ROW_PY: f32 = 8.0;
const ROW_H: f32 = 2.0 * ROW_PY + WORDS_H + 2.0 + META_H;
/// A row and the gap below it.
const STEP: f32 = ROW_H + CAPSULE.row_gap;
/// A day's label over its rows.
const DAY_H: f32 = METRICS.row_h_compact;
/// The digit's column: a 16 pt key, then the words.
const DIGIT: f32 = 16.0;

/// Row `i`'s key: its place in the list as filtered, which only typing or
/// a scope changes.
pub(in crate::rune_ui::paste_picker) fn row_name(i: usize) -> String {
    format!("paste-row-{i}")
}

/// How the list follows the selection: from its top when the picker opens
/// (the selection is then among the first rows, or revealed), and just far
/// enough to show a row the keys moved to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::rune_ui::paste_picker) enum Reveal {
    Top,
    Row(usize),
    Stay,
}

pub(in crate::rune_ui::paste_picker) fn reveal(
    opened: bool,
    was: usize,
    cursor: usize,
    rows: usize,
) -> Reveal {
    let selected = cursor < rows;
    if opened {
        if selected && cursor >= ROWS {
            Reveal::Row(cursor)
        } else {
            Reveal::Top
        }
    } else if selected && cursor != was {
        Reveal::Row(cursor)
    } else {
        Reveal::Stay
    }
}

/// Moves the list as `reveal` says.
pub(in crate::rune_ui::paste_picker) fn follow(tx: &mut Tx, reveal: Reveal) {
    match reveal {
        Reveal::Top => tx.scroll_to_y(RAIL, 0.0),
        Reveal::Row(i) => tx.scroll_into_view_in(RAIL, row_name(i)),
        Reveal::Stay => {}
    }
}

/// How long ago a row was made, by the local calendar.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::rune_ui::paste_picker) enum Day {
    Today,
    Yesterday,
    Earlier,
}

impl Day {
    pub(in crate::rune_ui::paste_picker) fn of(at: u64, now: u64) -> Self {
        use crate::history::stats::local_day;
        match local_day(now) - local_day(at) {
            ..=0 => Self::Today,
            1 => Self::Yesterday,
            _ => Self::Earlier,
        }
    }

    pub(in crate::rune_ui::paste_picker) fn label(self) -> &'static str {
        match self {
            Self::Today => tr("Today"),
            Self::Yesterday => tr("Yesterday"),
            Self::Earlier => tr("Earlier"),
        }
    }
}

/// One line of the list: a day's label, or a row by its index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Line {
    Day(Day),
    Row(usize),
}

/// The rows under their days' labels, newest first.
fn lines(rows: &[Entry], now: u64) -> Vec<Line> {
    let mut lines = Vec::with_capacity(rows.len() + 3);
    let mut last = None;
    for (i, entry) in rows.iter().enumerate() {
        let day = Day::of(entry.row.ready_at, now);
        if last != Some(day) {
            lines.push(Line::Day(day));
            last = Some(day);
        }
        lines.push(Line::Row(i));
    }
    lines
}

/// The rows, all of them, scrolling.
pub(super) fn list<S: 'static>(
    shown: &Shown,
    p: Paint,
    width: f32,
    pixels: impl Pixels<S>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let rows = view.rows.clone();
    let entry_count = rows.len();
    let lines: Arc<[Line]> = lines(&rows, shown.now).into();
    let (cursor, now, numbered) = (view.cursor, shown.now, view.query.is_empty());
    let count = lines.len();
    let day_headers: Vec<(usize, Day)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| match line {
            Line::Day(day) => Some((i, *day)),
            Line::Row(_) => None,
        })
        .collect();
    let day_indices: Vec<usize> = day_headers.iter().map(|&(i, _)| i).collect();
    let keys = lines.clone();
    let heights = lines.clone();
    let positions = lines.clone();
    let list = col()
        .key("paste-rows")
        .role("list")
        .label(tr("Paste"))
        .w_full()
        .padding(CAPSULE.row_inset)
        // Rows stop short of the scroll bar, which rests in view.
        .pr(scroll_gutter(p.k))
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            STEP,
            move |_: &S, i| -> Cow<'_, str> {
                match keys[i] {
                    Line::Day(day) => format!("paste-day-{day:?}").into(),
                    Line::Row(at) => row_name(at).into(),
                }
            },
            move |s: &S, i| match lines[i] {
                Line::Day(day) => day_label(p, day),
                Line::Row(at) => {
                    let digit = (numbered && at < 9).then_some(at + 1);
                    let line = line(
                        &rows[at],
                        at == cursor,
                        digit,
                        now,
                        p,
                        &|path, size| pixels(s, path, size),
                        act,
                    );
                    // The gap below each row, inside it, so every row stands
                    // one step below the one before.
                    col().w_full().pb(CAPSULE.row_gap).child(line)
                }
            },
        )
        // Row keys depend only on the day-header slots and row count (not
        // cursor or `view.revision`), so cursor movement and hover commits skip
        // O(N) re-keying across the full list.
        .virtual_rows_version((view.epoch, count, day_headers, numbered))
        .virtual_sticky_headers(day_indices)
        .virtual_row_heights(move |_: &S, i| match heights[i] {
            Line::Day(_) => DAY_H,
            Line::Row(_) => STEP,
        })
        .virtual_row_set_pos(move |i| match positions.get(i).copied() {
            Some(Line::Row(at)) => Some((at + 1, Some(entry_count))),
            Some(Line::Day(_)) | None => None,
        });
    let viewport = col()
        .key(RAIL)
        .w(width)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    // The bar rests in view, so the list's length shows before it moves.
    wheel::vertical::<S>(viewport, RAIL)
        .child(list)
        .scroll_bar_styled(scroll_style(p.k).always_visible())
        .w(width)
        .h_full()
        .min_h(0.0)
}

fn day_label(p: Paint, day: Day) -> El {
    let surface = if glass::on() {
        glass::GLASS.body()
    } else {
        p.k.c.bg_base
    };
    row()
        .key("day")
        .role("heading")
        .label(day.label())
        .w_full()
        .h(DAY_H)
        .px(CAPSULE.row_px)
        .fill(surface)
        .sticky_top(0.0)
        .center_y()
        .child(
            text(day.label())
                .font(p.k.ty.small_medium)
                .color(p.faint())
                .a11y_hidden(),
        )
}

/// One row: its digit, two lines of its words, and where and when; a
/// cancelled row says so with a tag. A press selects it by its frozen
/// identity, never its place.
fn line<S: 'static>(
    entry: &Entry,
    selected: bool,
    digit: Option<usize>,
    now: u64,
    p: Paint,
    pixels: &dyn Fn(&Path, Size) -> Option<rune::Pixels>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let c = &p.k.c;
    let cancelled = entry.row.cancelled;
    let age = event_age_at(entry.row.ready_at, now);
    let place = [entry.detail.application.clone(), Some(age)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let words = entry.row.preview.split_whitespace().collect::<Vec<_>>();
    let title = if words.is_empty() {
        kind(entry).to_owned()
    } else {
        words.join(" ")
    };
    let description = if cancelled {
        format!("{} · {place}", tr("Cancelled"))
    } else {
        place.clone()
    };
    let tag = cancelled.then(|| tone_tag(p, "cancelled", tr("Cancelled"), Tone::Warning));
    let meta = row()
        .key("meta")
        .h(META_H)
        .gap(6.0)
        .center_y()
        .children(tag)
        .child(
            text(place)
                .key("place")
                .font(p.tabular(p.meta()))
                .color(p.faint())
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .a11y_hidden();
    // The digit stays level with the first line; a one-line row's words
    // and meta sit centred in the row rather than over an empty line.
    let words = row()
        .key("lead-words")
        .gap(8.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(key_cap(p, digit, selected))
        .child(
            col()
                .key("words")
                .gap(2.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(title.clone())
                        .key("title")
                        .w_full()
                        .font(p.row_title())
                        .color(if cancelled { p.muted() } else { p.text() })
                        .wrap()
                        .max_lines(2)
                        .a11y_hidden(),
                )
                .child(meta),
        );
    let mut line = row()
        .key("paste-line")
        .role("listitem")
        .label(title)
        .description(description)
        .h(ROW_H)
        .px(CAPSULE.row_px)
        .py(ROW_PY)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.lg)
        .child(words)
        .children(matches!(entry.row.id, Id::Capture(_)).then(|| lead(p, entry, pixels)));
    if selected {
        line = line.fill(c.layer_02);
    }
    let id = entry.row.id.clone();
    line.hover(c.hover)
        .press(c.pressed)
        .hit()
        .focusable(false)
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Select(id.clone()), tx))
}

/// The row's digit, level with its first line, in a key's outline; an
/// empty column past the ninth row, or while typing, so every row's words
/// start on one edge.
fn key_cap(p: Paint, digit: Option<usize>, selected: bool) -> El {
    let c = &p.k.c;
    let column = row().key("digit").w(DIGIT).h(LINE).center().a11y_hidden();
    let Some(digit) = digit else {
        return column;
    };
    column.child(
        row()
            .size(DIGIT, DIGIT)
            .radius(p.k.radius.xs)
            .border(
                p.hair,
                if selected {
                    c.border_base
                } else {
                    c.border_weak
                },
            )
            .center()
            .child(
                text(digit.to_string())
                    .font(p.tabular(p.meta()))
                    .color(if selected { p.muted() } else { p.faint() }),
            ),
    )
}

/// A row's kind, for one with no words to show.
pub(in crate::rune_ui::paste_picker) fn kind(entry: &Entry) -> &'static str {
    match &entry.row.id {
        Id::Capture(_) => tr("Annotation"),
        Id::Dictation(_) if entry.row.cancelled => tr("Cancelled"),
        Id::Dictation(_) if entry.detail.raw => tr("Raw"),
        Id::Dictation(_) => tr("Dictation"),
    }
}

/// A capture's picture at the row's end, or its mark while it decodes.
fn lead(p: Paint, entry: &Entry, pixels: &dyn Fn(&Path, Size) -> Option<rune::Pixels>) -> El {
    let c = &p.k.c;
    let tile = el()
        .key("lead")
        .size(LEAD.0, LEAD.1)
        .radius(p.k.radius.sm)
        .fill(c.layer_01)
        .a11y_hidden();
    let rim = el()
        .absolute(0.0, 0.0)
        .size(LEAD.0, LEAD.1)
        .radius(p.k.radius.sm)
        .border(p.hair, c.border_weak);
    let picture = entry
        .detail
        .picture
        .as_deref()
        .and_then(|path| pixels(path, Size::Lead));
    match picture {
        Some(picture) => tile
            .clip_soft(0.0)
            .pixels_fit(&picture, SurfaceFit::Fill)
            .child(rim),
        None => tile
            .center()
            .child(icon(PICTURE_ICON, METRICS.icon).color(c.icon_muted))
            .child(rim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::paste_source;
    use crate::paste::recent::Row;

    /// Rows fall under Today, Yesterday, and Earlier by the local
    /// calendar, each label once, over its rows.
    #[test]
    fn rows_fall_under_their_days_labels_once_each() {
        let now = crate::history::now_ms();
        let day = 86_400_000;
        let rows: Vec<Entry> = [0, 0, day, 3 * day]
            .into_iter()
            .enumerate()
            .map(|(i, ago)| {
                Entry::from(Row {
                    cancelled: false,
                    id: Id::Dictation(paste_source::Id::Retained(i as u64)),
                    preview: String::new(),
                    ready_at: now - ago,
                })
            })
            .collect();
        assert_eq!(
            lines(&rows, now),
            [
                Line::Day(Day::Today),
                Line::Row(0),
                Line::Row(1),
                Line::Day(Day::Yesterday),
                Line::Row(2),
                Line::Day(Day::Earlier),
                Line::Row(3),
            ]
        );
    }
}
