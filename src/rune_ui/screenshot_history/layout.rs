//! Pure time-rail geometry: local days, capture groups, visual rows and
//! keyboard movement over the filtered newest-first rows.

use super::{CaptureKey, Shot};
use crate::calendar::date::{LocalDate, local_date};
use crate::desktop::i18n::{clock_time, tr, tr_named};

const DAY_H: f32 = 52.0;
const CAPTION_H: f32 = 25.0;
const LABEL_BAND: f32 = 32.0;
const GROUP_BOTTOM: f32 = 22.0;
const TILE_MIN_H: f32 = 119.0;
const TILE_RATIO: f32 = 1.5;
const INSET: f32 = 24.0;
const COMPACT_INSET: f32 = 12.0;
const LABEL_W: f32 = 96.0;
const AXIS_W: f32 = 11.0;
const CARD_LEAD: f32 = 20.0;
const COMPACT_LEAD: f32 = 12.0;
const GAP_X: f32 = 14.0;
const GAP_Y: f32 = 16.0;
const COMPACT_GAP_X: f32 = 8.0;
const COMPACT_GAP_Y: f32 = 12.0;
const MINUTE_MS: u64 = 60_000;
const ADJACENT_BREAK_MIN: u64 = 30;
const SPAN_BREAK_MIN: u64 = 60;
const MIN_GROUP: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    pub lines: Vec<Line>,
    pub columns: usize,
    pub tile_w: f32,
    pub tile_h: f32,
    pub inset: f32,
    pub compact: bool,
    pub gap: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    pub key: String,
    pub height: f32,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Day {
        at: usize,
        count: usize,
    },
    Cards {
        range: std::ops::Range<usize>,
        first: bool,
        last: bool,
        group_start: usize,
        group_len: usize,
        last_group: bool,
    },
}

impl Plan {
    /// The virtual row key holding the capture at `at`.
    pub(super) fn row_key(&self, at: usize) -> &str {
        self.lines
            .iter()
            .find(|line| match &line.kind {
                Kind::Cards { range, .. } => range.contains(&at),
                Kind::Day { .. } => false,
            })
            .map_or("", |line| line.key.as_str())
    }

    /// Move vertically by visual rows, clamping partial rows inside a burst
    /// and crossing bursts and days at their first or last capture.
    pub(super) fn vertical(&self, at: usize, delta: isize) -> usize {
        if delta == 0 || self.line_at(at).is_none() {
            return at;
        }
        let direction = delta.signum();
        let mut current = at;
        for _ in 0..delta.unsigned_abs() {
            let Some(next) = self.vertical_step(current, direction) else {
                break;
            };
            current = next;
        }
        current
    }

    fn line_at(&self, at: usize) -> Option<usize> {
        self.lines.iter().position(|line| match &line.kind {
            Kind::Cards { range, .. } => range.contains(&at),
            Kind::Day { .. } => false,
        })
    }

    fn vertical_step(&self, at: usize, direction: isize) -> Option<usize> {
        let index = self.line_at(at)?;
        let Kind::Cards {
            first,
            last,
            group_start,
            group_len,
            ..
        } = &self.lines[index].kind
        else {
            return None;
        };
        let columns = self.columns.max(1);
        if direction > 0 {
            if !*last {
                let end = group_start.saturating_add(*group_len);
                return Some(at.saturating_add(columns).min(end.saturating_sub(1)));
            }
            self.lines[index + 1..]
                .iter()
                .find_map(|line| match &line.kind {
                    Kind::Cards { range, .. } => Some(range.start),
                    Kind::Day { .. } => None,
                })
        } else {
            if !*first {
                return Some(at.saturating_sub(columns).max(*group_start));
            }
            self.lines[..index]
                .iter()
                .rev()
                .find_map(|line| match &line.kind {
                    Kind::Cards { range, .. } => Some(range.end.saturating_sub(1)),
                    Kind::Day { .. } => None,
                })
        }
    }
}

pub(super) fn plan(rows: &[Shot], width: f32) -> Plan {
    let width = width.max(0.0);
    let compact = width <= 665.0;
    let columns: usize = if width > 840.0 {
        4
    } else if width > 665.0 {
        3
    } else if width > 370.0 {
        2
    } else {
        1
    };
    let inset = if width <= 630.0 { COMPACT_INSET } else { INSET };
    let gap = if compact { COMPACT_GAP_X } else { GAP_X };
    let row_gap = if compact { COMPACT_GAP_Y } else { GAP_Y };
    let rail = if compact {
        AXIS_W + COMPACT_LEAD
    } else {
        LABEL_W + AXIS_W + CARD_LEAD
    };
    let gaps = gap * columns.saturating_sub(1) as f32;
    let cards = (width - 2.0 * inset - rail - gaps).max(0.0);
    let tile_w = cards / columns as f32;
    let tile_h = (tile_w / TILE_RATIO).max(TILE_MIN_H);

    let mut lines = Vec::new();
    let mut day_start = 0;
    while day_start < rows.len() {
        let day = day_of(rows[day_start].at_ms);
        let mut day_end = day_start + 1;
        while day_end < rows.len() && day_of(rows[day_end].at_ms) == day {
            day_end += 1;
        }
        lines.push(Line {
            key: day_key(day, rows[day_start].key),
            height: DAY_H,
            kind: Kind::Day {
                at: day_start,
                count: day_end - day_start,
            },
        });
        let groups = day_groups(rows, day_start, day_end);
        let last_group_index = groups.len().saturating_sub(1);
        for (group_index, &(group_start, group_end)) in groups.iter().enumerate() {
            let group_len = group_end - group_start;
            let last_group = group_index == last_group_index;
            let mut row_start = group_start;
            while row_start < group_end {
                let row_end = (row_start + columns).min(group_end);
                let first = row_start == group_start;
                let last = row_end == group_end;
                let mut height = tile_h + CAPTION_H;
                if compact && first {
                    height += LABEL_BAND;
                }
                height += if last { GROUP_BOTTOM } else { row_gap };
                lines.push(Line {
                    key: row_key_of(rows[row_start].key),
                    height,
                    kind: Kind::Cards {
                        range: row_start..row_end,
                        first,
                        last,
                        group_start,
                        group_len,
                        last_group,
                    },
                });
                row_start = row_end;
            }
        }
        day_start = day_end;
    }
    Plan {
        lines,
        columns,
        tile_w,
        tile_h,
        inset,
        compact,
        gap,
    }
}

fn bursts(rows: &[Shot], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut bursts = Vec::new();
    let mut group_start = start;
    while group_start < end {
        let newest = minute(rows[group_start].at_ms);
        let mut next = group_start + 1;
        while next < end {
            let bucket = minute(rows[next].at_ms);
            let previous = minute(rows[next - 1].at_ms);
            let gap = previous.saturating_sub(bucket);
            let span = newest.saturating_sub(bucket);
            if gap > ADJACENT_BREAK_MIN || span > SPAN_BREAK_MIN {
                break;
            }
            next += 1;
        }
        bursts.push((group_start, next));
        group_start = next;
    }
    bursts
}

/// Keep the 30/60 minute bursts, then merge groups smaller than three
/// captures inside the same filtered local day. Adjacent undersized groups
/// combine first so sparse captures form their own groups instead of being
/// absorbed one at a time into a full burst. Otherwise the undersized group
/// joins its nearest adjacent group by elapsed time; equal gaps pick the
/// newer pair (the earlier range in newest-first order). A day with one or
/// two captures ends as a single group of its available captures.
fn day_groups(rows: &[Shot], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut groups = bursts(rows, start, end);
    while groups.len() > 1 {
        let mut merged = None;
        for sparse_only in [true, false] {
            let mut best: Option<(u64, usize)> = None;
            for index in 0..groups.len() - 1 {
                let left_short = groups[index].1 - groups[index].0 < MIN_GROUP;
                let right_short = groups[index + 1].1 - groups[index + 1].0 < MIN_GROUP;
                let eligible = if sparse_only {
                    left_short && right_short
                } else {
                    left_short || right_short
                };
                if !eligible {
                    continue;
                }
                let gap = group_gap(rows, groups[index], groups[index + 1]);
                if match best {
                    Some((best_gap, _)) => gap < best_gap,
                    None => true,
                } {
                    best = Some((gap, index));
                }
            }
            if let Some((_, index)) = best {
                merged = Some(index);
                break;
            }
        }
        let Some(index) = merged else {
            break;
        };
        groups[index].1 = groups[index + 1].1;
        groups.remove(index + 1);
    }
    groups
}

fn group_gap(rows: &[Shot], newer: (usize, usize), older: (usize, usize)) -> u64 {
    rows[newer.1 - 1].at_ms.saturating_sub(rows[older.0].at_ms)
}

fn minute(ms: u64) -> u64 {
    ms / MINUTE_MS
}

fn day_of(ms: u64) -> Option<LocalDate> {
    local_date(i64::try_from(ms).ok()?)
}

fn day_key(day: Option<LocalDate>, first: CaptureKey) -> String {
    match day {
        Some(day) => format!(
            "history-day-{:04}-{:02}-{:02}",
            day.year, day.month, day.day
        ),
        None => format!("history-day-unknown-{}", identity(first)),
    }
}

fn row_key_of(key: CaptureKey) -> String {
    format!("history-row-{}", identity(key))
}

fn identity(key: CaptureKey) -> String {
    match key {
        CaptureKey::Screenshot(id) => format!("shot-{id}"),
        CaptureKey::Recording(id) => format!("recording-{id}"),
    }
}

/// `Today`, `Yesterday`, or a localized date for a local calendar day. Day
/// boundaries count calendar days, not elapsed hours, so 23- and 25-hour DST
/// days still read correctly.
pub(super) fn day_label(at_ms: u64, now_ms: u64) -> String {
    let Some(day) = day_of(at_ms) else {
        return String::new();
    };
    let Some(today) = day_of(now_ms) else {
        return String::new();
    };
    match today.days() - day.days() {
        0 => tr("Today").into(),
        1 => tr("Yesterday").into(),
        _ => {
            let months = tr("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec");
            let month = months
                .split_whitespace()
                .nth(day.month.saturating_sub(1) as usize)
                .unwrap_or("");
            let day_text = day.day.to_string();
            let year_text = day.year.to_string();
            let fields = [
                ("month", month),
                ("day", day_text.as_str()),
                ("year", year_text.as_str()),
            ];
            if today.year == day.year {
                tr_named("{month} {day}", &fields)
            } else {
                tr_named("{month} {day}, {year}", &fields)
            }
        }
    }
}

/// The local wall-clock time in the OS 12- or 24-hour cycle, optionally with
/// seconds (`1:05 PM`, `13:05`, `1:05:07 PM`, or `13:05:07`).
pub(super) fn clock(at_ms: u64, seconds: bool) -> String {
    let iso = crate::meeting::query::iso_local(at_ms);
    let hour = iso
        .get(11..13)
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let minute = iso
        .get(14..16)
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let second = iso
        .get(17..19)
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let base = clock_time(hour, minute);
    if !seconds {
        return base;
    }
    if let Some(clock) = base.strip_suffix(" AM") {
        return format!("{clock}:{second:02} AM");
    }
    if let Some(clock) = base.strip_suffix(" PM") {
        return format!("{clock}:{second:02} PM");
    }
    format!("{base}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::i18n::{apply, set_test_hour_cycle};
    use crate::meeting::query::parse_time;
    use rune::HourCycle;
    use std::path::PathBuf;

    fn at(local: &str) -> u64 {
        parse_time(local, 0, false).expect("valid local time")
    }

    fn shot(id: u64, at_ms: u64) -> Shot {
        Shot {
            key: CaptureKey::Screenshot(id),
            at_ms,
            original: PathBuf::new(),
            thumbnail: PathBuf::new(),
            duration_ms: 0,
            has_audio: false,
            file: None,
        }
    }

    fn group_lengths(plan: &Plan) -> Vec<usize> {
        group_ranges(plan)
            .iter()
            .map(|range| range.end - range.start)
            .collect()
    }

    fn group_ranges(plan: &Plan) -> Vec<std::ops::Range<usize>> {
        plan.lines
            .iter()
            .filter_map(|line| match &line.kind {
                Kind::Cards {
                    first: true,
                    group_start,
                    group_len,
                    ..
                } => Some(*group_start..*group_start + *group_len),
                _ => None,
            })
            .collect()
    }

    fn last_group_flags(plan: &Plan) -> Vec<bool> {
        plan.lines
            .iter()
            .filter_map(|line| match &line.kind {
                Kind::Cards {
                    first: true,
                    last_group,
                    ..
                } => Some(*last_group),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn width_breakpoints_set_columns_compact_inset_gaps_and_tile_size() {
        for (width, columns, compact, inset, gap) in [
            (0.0_f32, 1, true, 12.0, 8.0),
            (370.0, 1, true, 12.0, 8.0),
            (371.0, 2, true, 12.0, 8.0),
            (630.0, 2, true, 12.0, 8.0),
            (631.0, 2, true, 24.0, 8.0),
            (665.0, 2, true, 24.0, 8.0),
            (666.0, 3, false, 24.0, 14.0),
            (840.0, 3, false, 24.0, 14.0),
            (841.0, 4, false, 24.0, 14.0),
        ] {
            let plan = plan(&[], width);
            assert_eq!(plan.columns, columns, "width {width}");
            assert_eq!(plan.compact, compact, "width {width}");
            assert_eq!(plan.inset, inset, "width {width}");
            assert_eq!(plan.gap, gap, "width {width}");
            assert!(plan.lines.is_empty(), "width {width}");
            let rail = if compact {
                AXIS_W + COMPACT_LEAD
            } else {
                LABEL_W + AXIS_W + CARD_LEAD
            };
            let expected_w = ((width - 2.0 * inset - rail - gap * (columns - 1) as f32).max(0.0))
                / columns as f32;
            assert!(
                (plan.tile_w - expected_w).abs() < 1e-3,
                "tile width at {width}: {} vs {expected_w}",
                plan.tile_w
            );
            let expected_h = (expected_w / TILE_RATIO).max(TILE_MIN_H);
            assert!(
                (plan.tile_h - expected_h).abs() < 1e-3,
                "tile height at {width}: {} vs {expected_h}",
                plan.tile_h
            );
        }
        let wide = plan(&[], 1132.0);
        assert_eq!(wide.columns, 4);
        assert!((wide.tile_w - 228.75).abs() < 1e-3);
        assert!((wide.tile_h - 152.5).abs() < 1e-3);

        let narrow = plan(&[], 600.0);
        assert_eq!(narrow.columns, 2);
        assert!(narrow.compact);
        assert_eq!(narrow.inset, 12.0);
        assert_eq!(narrow.gap, 8.0);
        assert!((narrow.tile_w - 272.5).abs() < 1e-3);
        assert!((narrow.tile_h - 272.5 / 1.5).abs() < 1e-3);

        let tiny = plan(&[], 30.0);
        assert_eq!(tiny.columns, 1);
        assert_eq!(tiny.tile_w, 0.0);
        assert_eq!(tiny.tile_h, TILE_MIN_H);
    }

    #[test]
    fn local_midnight_splits_days_and_counts_each_day() {
        let before = at("2026-11-18T23:59:30");
        let after = at("2026-11-19T00:00:00");
        let rows = [shot(1, after), shot(2, before), shot(3, before - MINUTE_MS)];
        let plan = plan(&rows, 1132.0);
        assert_eq!(plan.lines.len(), 4);
        assert_eq!(plan.lines[0].kind, Kind::Day { at: 0, count: 1 });
        assert_eq!(plan.lines[0].height, DAY_H);
        assert_eq!(plan.lines[0].key, "history-day-2026-11-19");
        assert!(matches!(
            &plan.lines[1].kind,
            Kind::Cards {
                range,
                first: true,
                last: true,
                group_start: 0,
                group_len: 1,
                last_group: true,
            } if range.start == 0 && range.end == 1
        ));
        assert_eq!(plan.lines[2].kind, Kind::Day { at: 1, count: 2 });
        assert_eq!(plan.lines[2].height, DAY_H);
        assert_eq!(plan.lines[2].key, "history-day-2026-11-18");
        assert!(matches!(
            &plan.lines[3].kind,
            Kind::Cards {
                range,
                first: true,
                last: true,
                group_start: 1,
                group_len: 2,
                last_group: true,
            } if range.start == 1 && range.end == 3
        ));
        assert_eq!(day_label(after, after), "Today");
        assert_eq!(day_label(before, after), "Yesterday");
    }

    #[test]
    fn bursts_break_after_thirty_adjacent_minutes_or_a_sixty_minute_span() {
        let base = at("2026-11-18T12:00:00");
        let minutes = |n: u64| base - n * MINUTE_MS;

        // Exact boundaries stay together: 30-minute steps and a 60-minute span.
        let rows = [
            shot(1, minutes(0)),
            shot(2, minutes(30)),
            shot(3, minutes(60)),
            shot(4, minutes(61)),
            shot(5, minutes(92)),
        ];
        assert_eq!(bursts(&rows, 0, rows.len()), [(0, 3), (3, 4), (4, 5)]);
        assert_eq!(group_lengths(&plan(&rows, 1132.0)), [5]);
        assert_eq!(last_group_flags(&plan(&rows, 1132.0)), [true]);

        // A 31-minute adjacent gap breaks even inside the 60-minute span.
        let adjacent = [shot(1, minutes(0)), shot(2, minutes(31))];
        assert_eq!(bursts(&adjacent, 0, adjacent.len()), [(0, 1), (1, 2)]);
        assert_eq!(group_lengths(&plan(&adjacent, 1132.0)), [2]);

        // A 61-minute span breaks with only a 1-minute adjacent step. The
        // 30-minute steps reach 60 minutes together before the 61st breaks it.
        let span = [
            shot(1, minutes(0)),
            shot(2, minutes(30)),
            shot(3, minutes(60)),
            shot(4, minutes(61)),
        ];
        assert_eq!(bursts(&span, 0, span.len()), [(0, 3), (3, 4)]);
        assert_eq!(group_lengths(&plan(&span, 1132.0)), [4]);
    }

    #[test]
    fn full_bursts_keep_exact_boundaries_and_stay_separate() {
        let base = at("2026-11-18T12:00:00");
        let minutes = |n: u64| base - n * MINUTE_MS;

        let adjacent = [
            shot(1, minutes(0)),
            shot(2, minutes(1)),
            shot(3, minutes(2)),
            shot(4, minutes(33)),
            shot(5, minutes(34)),
            shot(6, minutes(35)),
        ];
        assert_eq!(bursts(&adjacent, 0, adjacent.len()), [(0, 3), (3, 6)]);
        let adjacent_plan = plan(&adjacent, 1132.0);
        assert_eq!(group_ranges(&adjacent_plan), [0..3, 3..6]);
        assert_eq!(last_group_flags(&adjacent_plan), [false, true]);

        let span = [
            shot(1, minutes(0)),
            shot(2, minutes(30)),
            shot(3, minutes(60)),
            shot(4, minutes(61)),
            shot(5, minutes(91)),
            shot(6, minutes(121)),
        ];
        assert_eq!(bursts(&span, 0, span.len()), [(0, 3), (3, 6)]);
        let span_plan = plan(&span, 1132.0);
        assert_eq!(group_ranges(&span_plan), [0..3, 3..6]);
        assert_eq!(last_group_flags(&span_plan), [false, true]);
    }

    #[test]
    fn short_groups_merge_with_nearest_adjacent_group_and_ties_pick_newer() {
        let base = at("2026-11-18T12:00:00");
        let minutes = |n: u64| base - n * MINUTE_MS;
        let rows = |short_min: u64, next_min: u64| {
            [
                shot(1, minutes(0)),
                shot(2, minutes(1)),
                shot(3, minutes(2)),
                shot(4, minutes(short_min)),
                shot(5, minutes(next_min)),
                shot(6, minutes(next_min + 1)),
                shot(7, minutes(next_min + 2)),
            ]
        };

        // Base bursts are [3, 1, 3]; the singleton joins the closer older burst.
        let older = rows(34, 65);
        assert_eq!(bursts(&older, 0, older.len()), [(0, 3), (3, 4), (4, 7)]);
        assert_eq!(group_ranges(&plan(&older, 1132.0)), [0..3, 3..7]);

        // The singleton joins the closer newer burst.
        let newer = rows(33, 65);
        assert_eq!(group_ranges(&plan(&newer, 1132.0)), [0..4, 4..7]);

        // Equal 31-minute gaps break toward the earlier, newer pair.
        let tied = rows(33, 64);
        assert_eq!(group_ranges(&plan(&tied, 1132.0)), [0..4, 4..7]);
    }

    #[test]
    fn sparse_neighbors_combine_before_attaching_to_full_groups() {
        let base = at("2026-11-18T12:00:00");
        let minutes = |n: u64| base - n * MINUTE_MS;
        let rows = [
            shot(1, minutes(0)),
            shot(2, minutes(1)),
            shot(3, minutes(2)),
            shot(4, minutes(33)),
            shot(5, minutes(100)),
            shot(6, minutes(131)),
            shot(7, minutes(132)),
            shot(8, minutes(133)),
        ];
        assert_eq!(
            bursts(&rows, 0, rows.len()),
            [(0, 3), (3, 4), (4, 5), (5, 8)]
        );
        // The two singletons merge across their 67-minute gap before the pair
        // attaches to the newer burst on the tied 31-minute boundary gap.
        assert_eq!(group_ranges(&plan(&rows, 1132.0)), [0..5, 5..8]);
    }

    #[test]
    fn all_singleton_day_forms_several_groups_instead_of_one() {
        let base = at("2026-11-18T20:00:00");
        let singletons = |gaps: &[u64]| {
            let mut at_ms = base;
            let mut rows = vec![shot(1, at_ms)];
            for (index, &gap) in gaps.iter().enumerate() {
                at_ms -= gap * MINUTE_MS;
                rows.push(shot(index as u64 + 2, at_ms));
            }
            rows
        };
        let uniform = singletons(&[120; 8]);
        assert_eq!(bursts(&uniform, 0, uniform.len()).len(), 9);
        let uniform_plan = plan(&uniform, 1132.0);
        assert_eq!(group_ranges(&uniform_plan), [0..3, 3..6, 6..9]);
        assert_eq!(last_group_flags(&uniform_plan), [false, false, true]);

        // Decreasing gaps would let one greedy chain swallow the whole day.
        let decreasing = singletons(&[120, 115, 110, 105, 100, 95, 90]);
        assert_eq!(bursts(&decreasing, 0, decreasing.len()).len(), 8);
        let decreasing_plan = plan(&decreasing, 1132.0);
        assert_eq!(group_ranges(&decreasing_plan), [0..5, 5..8]);
        assert_eq!(last_group_flags(&decreasing_plan), [false, true]);
    }

    #[test]
    fn days_with_one_or_two_captures_stay_single_groups_without_crossing_midnight() {
        let next_day = at("2026-11-19T00:00:00");
        let late = at("2026-11-18T23:59:30");
        let early = at("2026-11-18T20:00:00");
        let rows = [shot(1, next_day), shot(2, late), shot(3, early)];
        let plan = plan(&rows, 1132.0);
        assert_eq!(plan.lines.len(), 4);
        assert_eq!(plan.lines[0].kind, Kind::Day { at: 0, count: 1 });
        assert_eq!(plan.lines[0].key, "history-day-2026-11-19");
        assert_eq!(plan.lines[2].kind, Kind::Day { at: 1, count: 2 });
        assert_eq!(plan.lines[2].key, "history-day-2026-11-18");
        assert_eq!(group_ranges(&plan), [0..1, 1..3]);
        assert_eq!(group_lengths(&plan), [1, 2]);
    }

    #[test]
    fn partial_rows_and_compact_label_bands_carry_expected_heights_and_keys() {
        let base = at("2026-11-18T12:00:00");
        let rows: Vec<Shot> = (0..5)
            .map(|index| shot(index as u64 + 1, base - index * MINUTE_MS))
            .collect();
        let wide = plan(&rows, 1132.0);
        assert_eq!(wide.lines.len(), 3);
        assert_eq!(wide.lines[0].kind, Kind::Day { at: 0, count: 5 });
        assert_eq!(wide.lines[0].height, DAY_H);
        let Kind::Cards {
            range: first_range,
            first: first_first,
            last: first_last,
            group_start: first_group_start,
            group_len: first_group_len,
            last_group: first_last_group,
        } = &wide.lines[1].kind
        else {
            panic!("expected first card row");
        };
        assert_eq!(first_range, &(0..4));
        assert!(*first_first);
        assert!(!*first_last);
        assert_eq!(*first_group_start, 0);
        assert_eq!(*first_group_len, 5);
        assert!(*first_last_group);
        assert!((wide.lines[1].height - (wide.tile_h + CAPTION_H + GAP_Y)).abs() < 1e-3);
        let Kind::Cards {
            range: last_range,
            first: last_first,
            last: last_last,
            group_start: last_group_start,
            group_len: last_group_len,
            last_group: last_last_group,
        } = &wide.lines[2].kind
        else {
            panic!("expected partial card row");
        };
        assert_eq!(last_range, &(4..5));
        assert!(!*last_first);
        assert!(*last_last);
        assert_eq!(*last_group_start, 0);
        assert_eq!(*last_group_len, 5);
        assert!(*last_last_group);
        assert!((wide.lines[2].height - (wide.tile_h + CAPTION_H + GROUP_BOTTOM)).abs() < 1e-3);

        for at in 0..5 {
            let key = wide.row_key(at);
            assert!(!key.is_empty());
            if at < 4 {
                assert_eq!(key, wide.lines[1].key);
            } else {
                assert_eq!(key, wide.lines[2].key);
            }
        }
        assert_ne!(wide.lines[1].key, wide.lines[2].key);
        assert_eq!(wide.vertical(0, 1), 4);
        assert_eq!(wide.vertical(3, 1), 4);
        assert_eq!(wide.vertical(4, 1), 4);
        assert_eq!(wide.vertical(4, -1), 0);
        assert_eq!(wide.vertical(4, 0), 4);

        let compact = plan(&rows[..3], 600.0);
        assert!(compact.compact);
        assert_eq!(compact.lines.len(), 3);
        let Kind::Cards {
            range: compact_first,
            first: compact_first_row,
            last: compact_first_last,
            ..
        } = &compact.lines[1].kind
        else {
            panic!("expected compact first row");
        };
        assert_eq!(compact_first, &(0..2));
        assert!(*compact_first_row);
        assert!(!*compact_first_last);
        assert!(
            (compact.lines[1].height - (compact.tile_h + CAPTION_H + LABEL_BAND + COMPACT_GAP_Y))
                .abs()
                < 1e-3
        );
        let Kind::Cards {
            range: compact_last,
            first: compact_last_first,
            last: compact_last_last,
            ..
        } = &compact.lines[2].kind
        else {
            panic!("expected compact partial row");
        };
        assert_eq!(compact_last, &(2..3));
        assert!(!*compact_last_first);
        assert!(*compact_last_last);
        assert!(
            (compact.lines[2].height - (compact.tile_h + CAPTION_H + GROUP_BOTTOM)).abs() < 1e-3
        );
        assert_eq!(compact.vertical(1, 1), 2);
        assert_eq!(compact.vertical(2, -1), 0);
    }

    #[test]
    fn vertical_crosses_groups_and_days_and_stays_at_edges() {
        let day_one = at("2026-11-18T12:00:00");
        let day_two = at("2026-11-17T12:00:00");
        let rows = [
            shot(1, day_one),
            shot(2, day_one - MINUTE_MS),
            shot(3, day_one - 2 * MINUTE_MS),
            shot(4, day_one - 120 * MINUTE_MS),
            shot(5, day_two),
        ];
        let plan = plan(&rows, 600.0);
        assert_eq!(plan.columns, 2);
        assert_eq!(plan.lines.len(), 5);
        assert_eq!(plan.lines[0].kind, Kind::Day { at: 0, count: 4 });
        assert_eq!(plan.lines[3].kind, Kind::Day { at: 4, count: 1 });
        let Kind::Cards {
            range,
            first,
            last,
            group_start,
            group_len,
            last_group,
        } = &plan.lines[1].kind
        else {
            panic!("expected first visual row");
        };
        assert_eq!(range, &(0..2));
        assert!(*first);
        assert!(!*last);
        assert_eq!(*group_start, 0);
        assert_eq!(*group_len, 4);
        assert!(*last_group);
        let Kind::Cards {
            range, last_group, ..
        } = &plan.lines[2].kind
        else {
            panic!("expected second visual row");
        };
        assert_eq!(range, &(2..4));
        assert!(*last_group);
        let Kind::Cards {
            last_group: day_end,
            ..
        } = &plan.lines[4].kind
        else {
            panic!("expected older day's capture");
        };
        assert!(*day_end);

        assert_eq!(plan.vertical(0, 1), 2);
        assert_eq!(plan.vertical(1, 1), 3);
        assert_eq!(plan.vertical(2, 1), 4);
        assert_eq!(plan.vertical(3, 1), 4);
        assert_eq!(plan.vertical(4, 1), 4);
        assert_eq!(plan.vertical(4, -1), 3);
        assert_eq!(plan.vertical(3, -1), 1);
        assert_eq!(plan.vertical(2, -1), 0);
        assert_eq!(plan.vertical(0, -1), 0);
        assert_eq!(plan.vertical(1, -1), 1);
        assert_eq!(plan.vertical(0, 2), 4);
        assert_eq!(plan.vertical(4, -8), 1);
        assert_eq!(plan.vertical(99, 1), 99);
    }

    #[test]
    fn day_labels_use_local_calendar_days_across_dst_and_clock_keeps_seconds() {
        apply(Some("en"));
        assert_eq!(
            day_label(at("2026-03-08T23:30:00"), at("2026-03-09T00:01:00")),
            "Yesterday"
        );
        assert_eq!(
            day_label(at("2026-03-09T00:01:00"), at("2026-03-09T00:01:00")),
            "Today"
        );
        assert_eq!(
            day_label(at("2026-11-01T00:30:00"), at("2026-11-01T23:59:00")),
            "Today"
        );
        assert_eq!(
            day_label(at("2026-10-31T23:30:00"), at("2026-11-01T23:59:00")),
            "Yesterday"
        );
        assert_eq!(
            day_label(at("2026-11-18T23:59:59"), at("2026-11-19T00:00:00")),
            "Yesterday"
        );
        assert_eq!(
            day_label(at("2026-11-16T12:00:00"), at("2026-11-18T12:00:00")),
            "Nov 16"
        );
        assert_eq!(
            day_label(at("2025-12-31T12:00:00"), at("2026-01-01T12:00:00")),
            "Yesterday"
        );
        assert_eq!(
            day_label(at("2025-12-30T12:00:00"), at("2026-01-01T12:00:00")),
            "Dec 30, 2025"
        );

        apply(Some("fr"));
        assert_eq!(
            day_label(at("2026-11-18T12:00:00"), at("2026-11-18T12:00:00")),
            "Aujourd'hui"
        );
        assert_eq!(
            day_label(at("2026-11-17T12:00:00"), at("2026-11-18T12:00:00")),
            "Hier"
        );
        assert_eq!(
            day_label(at("2026-11-16T12:00:00"), at("2026-11-18T12:00:00")),
            "16 nov."
        );
        assert_eq!(
            day_label(at("2025-12-30T12:00:00"), at("2026-01-01T12:00:00")),
            "30 déc. 2025"
        );

        let midnight = at("2026-11-18T00:00:05");
        let afternoon = at("2026-11-18T13:05:07");
        set_test_hour_cycle(Some(HourCycle::H24));
        assert_eq!(clock(midnight, false), "00:00");
        assert_eq!(clock(midnight, true), "00:00:05");
        assert_eq!(clock(afternoon, false), "13:05");
        assert_eq!(clock(afternoon, true), "13:05:07");
        set_test_hour_cycle(Some(HourCycle::H12));
        assert_eq!(clock(midnight, false), "12:00 AM");
        assert_eq!(clock(midnight, true), "12:00:05 AM");
        assert_eq!(clock(afternoon, false), "1:05 PM");
        assert_eq!(clock(afternoon, true), "1:05:07 PM");
        set_test_hour_cycle(None);
        apply(Some("en"));
    }
}
