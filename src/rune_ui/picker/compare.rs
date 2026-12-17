//! The picker's first view: the saved language's first three models side
//! by side, measured row by row, with the best value in each row read
//! first, and a way to every other model.

use rune::{El, col, el, row, text};

use super::facts::{
    self as facts, Entry, State, errors, errors_heading, errors_label, progress_line, tnum,
};
use super::{self as picker, View};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::Paint;
use crate::transcription::models::{Recommendation, TranscriptionModelId};

pub(super) const WIDTH: f32 = 800.0;
const LABEL: f32 = 156.0;
const PAD: f32 = 24.0;
const HEAD: f32 = 124.0;
const ROW: f32 = 40.0;
const ACTION: f32 = 48.0;
const COLUMNS: usize = 3;

/// The columns: the first three models that speak the language, with the
/// one being prepared, else the one in use, in the last place when the
/// three leave it out. The model in use (`first`) takes the first
/// column and the rest follow without it.
fn columns(entries: &[Entry], first: Option<TranscriptionModelId>) -> Vec<&Entry> {
    let pinned = first.and_then(|id| {
        entries
            .iter()
            .find(|entry| entry.def.id == id && entry.supports)
    });
    let mut shown: Vec<&Entry> = pinned
        .into_iter()
        .chain(
            entries
                .iter()
                .filter(|entry| entry.supports && Some(entry.def.id) != first),
        )
        .take(COLUMNS)
        .collect();
    let left_out = |entry: &&Entry| shown.iter().all(|column| column.def.id != entry.def.id);
    let extra = entries
        .iter()
        .find(|entry| entry.supports && entry.preparing() && left_out(entry))
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.supports && entry.in_use() && left_out(entry))
        });
    if let Some(extra) = extra {
        if shown.len() == COLUMNS {
            shown.pop();
        }
        shown.push(extra);
    }
    shown
}

struct Measure {
    key: &'static str,
    label: &'static str,
    values: Vec<String>,
    /// Higher is better; `None` has nothing to compare.
    scores: Vec<Option<f64>>,
}

impl Measure {
    /// The column whose value reads first: the one best score.
    fn best(&self) -> Option<usize> {
        let top = self
            .scores
            .iter()
            .flatten()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let mut best = self
            .scores
            .iter()
            .enumerate()
            .filter(|(_, score)| **score == Some(top));
        match (best.next(), best.next()) {
            (Some((index, _)), None) => Some(index),
            _ => None,
        }
    }
}

fn measures(ui: &Ui, shown: &[&Entry], language: &str) -> Vec<Measure> {
    let mut measures = vec![Measure {
        key: "wait",
        label: tr("Wait when you stop"),
        values: shown
            .iter()
            .map(|entry| facts::wait_label(&entry.def))
            .collect(),
        scores: shown
            .iter()
            .map(|entry| facts::wait_score(&entry.def))
            .collect(),
    }];
    // Wrong words only where at least one column was measured in the
    // language, in the first measured column's terms.
    let measured: Vec<_> = shown
        .iter()
        .map(|entry| errors(&entry.def, language))
        .collect();
    if let Some((metric, _)) = measured.iter().flatten().next().copied() {
        let same = |found: &Option<(_, f64)>| found.filter(|(other, _)| *other == metric);
        measures.push(Measure {
            key: "wrong",
            label: errors_heading(metric),
            values: measured
                .iter()
                .map(|found| {
                    same(found)
                        .map_or_else(|| tr("Not measured").into(), |(_, per)| errors_label(per))
                })
                .collect(),
            scores: measured
                .iter()
                .map(|found| same(found).map(|(_, per)| per))
                .collect(),
        });
    }
    measures.push(Measure {
        key: "languages",
        label: tr("Languages"),
        values: shown
            .iter()
            .map(|entry| facts::languages_label(&entry.def))
            .collect(),
        scores: shown
            .iter()
            .map(|entry| Some(facts::language_count(&entry.def) as f64))
            .collect(),
    });
    measures.push(Measure {
        key: "vocabulary",
        label: tr("Reads your vocabulary"),
        values: shown
            .iter()
            .map(|entry| {
                if facts::reads_vocabulary(ui, &entry.def) {
                    tr("Yes")
                } else {
                    "—"
                }
                .into()
            })
            .collect(),
        scores: shown
            .iter()
            .map(|entry| facts::reads_vocabulary(ui, &entry.def).then_some(1.0))
            .collect(),
    });
    measures
}

fn rule(p: Paint) -> El {
    el().key("rule").h(p.hair).w_full().fill(p.k.c.border_weak)
}

/// One row's cell: a rule over the content.
fn cell(p: Paint, key: &str, height: f32, content: El) -> El {
    col()
        .key(key.to_owned())
        .h(height)
        .child(rule(p))
        .child(row().key("cell").grow(1.0).center_y().child(content))
}

/// Narrower than this, three side-by-side columns plus a label rail would
/// crowd buttons and names, so each model stacks as a full-width card.
const STACK_WIDTH: f32 = 560.0;
const COMPACT_HEAD: f32 = 148.0;
const COMPACT_LABEL: f32 = 112.0;

pub(super) fn body(ui: &Ui, p: Paint, entries: &[Entry], language: &str, panel_w: f32) -> El {
    let c = &p.k.c;
    let shown = columns(entries, picker::pinned(ui));
    let measures = measures(ui, &shown, language);
    let compact = panel_w < WIDTH;
    let pad = if compact { 16.0 } else { PAD };

    // The one main action: the recommended model, unless it is in use.
    let primary = shown.iter().position(|entry| {
        entry.recommendation == Some(Recommendation::Recommended) && entry.state.choosable()
    });

    let comparison = if panel_w < STACK_WIDTH {
        stacked(ui, p, &shown, &measures, primary, pad)
    } else {
        let label_w = if compact { COMPACT_LABEL } else { LABEL };
        let head_h = if compact { COMPACT_HEAD } else { HEAD };
        let col_px = if compact { 10.0 } else { 16.0 };
        let width = (panel_w - 2.0 * p.hair - 2.0 * pad - label_w).max(0.0)
            / shown.len().max(COLUMNS) as f32;

        let mut labels = col()
            .key("labels")
            .w(label_w)
            .child(el().key("head").h(head_h));
        for measure in &measures {
            let label = text(measure.label)
                .key("label")
                .font(p.k.ty.ui)
                .color(p.muted());
            let label = if compact {
                label.grow(1.0).shrink().min_w(0.0).pr(8.0).wrap()
            } else {
                label
            };
            labels = labels.child(cell(p, measure.key, ROW, label));
        }
        labels = labels.child(cell(p, "action", ACTION, el()));

        let mut table = row().key("compare").px(pad).pt(8.0).child(labels);
        for (index, entry) in shown.iter().enumerate() {
            let recommended = entry.recommendation == Some(Recommendation::Recommended);
            let eyebrow = eyebrow_for(ui, entry, &shown, &measures, index);
            let name = text(entry.def.name.as_ref())
                .key("name")
                .font(p.k.ty.body_medium)
                .color(p.text());
            let name = if compact { name.wrap() } else { name };
            let head = col()
                .key("head")
                .h(head_h)
                .px(col_px)
                .pt(16.0)
                .gap(4.0)
                .child(
                    text(eyebrow)
                        .key("eyebrow")
                        .font(p.k.ty.small_medium)
                        .color(if recommended { p.accent() } else { p.faint() }),
                )
                .child(name)
                .child(
                    text(facts::blurb(&entry.def))
                        .key("blurb")
                        .font(p.k.ty.caption())
                        .color(p.muted())
                        .wrap(),
                );
            // A group named by its model, so its action reads with it.
            let mut column = col()
                .key(format!("model{index}"))
                .role("group")
                .label(entry.def.name.as_ref())
                .w(width)
                .radius(p.k.radius.lg)
                .child(head);
            if entry.in_use() {
                column = column.fill(c.layer_01);
            }
            for measure in &measures {
                let best = measure.best() == Some(index);
                let mut value = row().key("value").px(col_px).gap(6.0).center_y();
                if measure.key == "vocabulary" && measure.scores[index].is_some() {
                    value = value.child(rune::icon(p.k.glyph.check_small, 16.0).color(c.icon_base));
                }
                value = value.child(
                    text(measure.values[index].clone())
                        .key("text")
                        .font(tnum(if best { p.k.ty.ui_medium } else { p.k.ty.ui }))
                        .color(if best { p.text() } else { p.muted() }),
                );
                column = column.child(cell(p, measure.key, ROW, value));
            }
            let action = model_action(p, entry, primary == Some(index));
            column = column.child(cell(
                p,
                "action",
                ACTION,
                row().key("slot").w_full().px(col_px).child(action),
            ));
            table = table.child(column);
        }
        table
    };

    let mut body = col().key("compare-view").child(comparison);
    let rest = entries.len().saturating_sub(shown.len());
    if rest > 0 {
        body = body.child(
            row().key("more").px(pad - 12.0).pt(4.0).pb(12.0).child(
                row()
                    .key("more-models")
                    .role("button")
                    .label(more_label(rest))
                    .h(40.0)
                    .px(12.0)
                    .gap(8.0)
                    .grow(1.0)
                    .center_y()
                    .radius(p.k.radius.md)
                    .hover(c.hover)
                    .press(c.pressed)
                    .on_press(|ui: &mut Ui| picker::show(ui, View::All))
                    .child(
                        text(more_label(rest))
                            .key("label")
                            .font(p.k.ty.ui)
                            .color(p.muted())
                            .grow(1.0),
                    )
                    .child(
                        rune::icon(&rune_theme_opencode::icons::CHEVRON_RIGHT, 16.0)
                            .color(c.icon_muted),
                    ),
            ),
        );
    } else {
        body = body.child(el().key("end").h(16.0));
    }
    body
}

fn eyebrow_for(
    ui: &Ui,
    entry: &Entry,
    shown: &[&Entry],
    measures: &[Measure],
    index: usize,
) -> &'static str {
    // An eyebrow that a row's bold value already says goes.
    match facts::role(ui, entry, shown) {
        Some((_, Some(key)))
            if measures
                .iter()
                .any(|measure| measure.key == key && measure.best() == Some(index)) =>
        {
            ""
        }
        Some((label, _)) => label,
        None => "",
    }
}

fn model_action(p: Paint, entry: &Entry, primary: bool) -> El {
    match &entry.state {
        State::InUse => facts::in_use(p),
        State::Preparing { .. } => progress_line(p, entry),
        _ if entry.def.available() => facts::choose_button(p, entry, primary),
        _ => el(),
    }
}

/// Stacked comparison cards for narrow zoomed viewports (e.g. 2× text scaling
/// in an unresized window) where three side-by-side columns would clip.
fn stacked(
    ui: &Ui,
    p: Paint,
    shown: &[&Entry],
    measures: &[Measure],
    primary: Option<usize>,
    pad: f32,
) -> El {
    let c = &p.k.c;
    let mut stack = col().key("compare").px(pad).pt(8.0).gap(12.0);
    for (index, entry) in shown.iter().enumerate() {
        let recommended = entry.recommendation == Some(Recommendation::Recommended);
        let eyebrow = eyebrow_for(ui, entry, shown, measures, index);
        let mut head = col().key("head").gap(2.0);
        if !eyebrow.is_empty() {
            head = head.child(
                text(eyebrow)
                    .key("eyebrow")
                    .font(p.k.ty.small_medium)
                    .color(if recommended { p.accent() } else { p.faint() }),
            );
        }
        head = head
            .child(
                text(entry.def.name.as_ref())
                    .key("name")
                    .font(p.k.ty.body_medium)
                    .color(p.text())
                    .wrap(),
            )
            .child(
                text(facts::blurb(&entry.def))
                    .key("blurb")
                    .font(p.k.ty.caption())
                    .color(p.muted())
                    .wrap(),
            );
        let mut card = col()
            .key(format!("model{index}"))
            .role("group")
            .label(entry.def.name.as_ref())
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .radius(p.k.radius.lg)
            .border(p.hair, c.border_weak)
            .child(head);
        if entry.in_use() {
            card = card.fill(c.layer_01);
        }
        let mut rows = col().key("facts").gap(4.0);
        for measure in measures {
            let best = measure.best() == Some(index);
            let mut value = row().key("value").gap(4.0).center_y();
            if measure.key == "vocabulary" && measure.scores[index].is_some() {
                value = value.child(rune::icon(p.k.glyph.check_small, 14.0).color(c.icon_base));
            }
            value = value.child(
                text(measure.values[index].clone())
                    .key("text")
                    .font(tnum(if best { p.k.ty.ui_medium } else { p.k.ty.ui }))
                    .color(if best { p.text() } else { p.muted() }),
            );
            rows = rows.child(
                row()
                    .key(measure.key)
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(measure.label)
                            .key("label")
                            .font(p.k.ty.small)
                            .color(p.muted())
                            .grow(1.0)
                            .shrink()
                            .wrap(),
                    )
                    .child(value),
            );
        }
        let action = model_action(p, entry, primary == Some(index));
        card = card
            .child(rule(p))
            .child(rows)
            .child(row().key("slot").w_full().pt(4.0).child(action));
        stack = stack.child(card);
    }
    stack
}

fn more_label(count: usize) -> String {
    if count == 1 {
        tr("1 more model").into()
    } else {
        tr_fill("{} more models", &count.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(scores: &[Option<f64>]) -> Measure {
        Measure {
            key: "test",
            label: "",
            values: Vec::new(),
            scores: scores.to_vec(),
        }
    }

    fn entries(language: &str) -> Vec<Entry> {
        crate::transcription::models::picker_models(language)
            .into_iter()
            .map(|(def, recommendation)| Entry {
                supports: def.supports_language(language),
                def,
                recommendation,
                state: State::NotDownloaded,
            })
            .collect()
    }

    fn ids(shown: &[&Entry]) -> Vec<TranscriptionModelId> {
        shown.iter().map(|entry| entry.def.id).collect()
    }

    #[test]
    fn the_model_in_use_takes_the_first_column_only_when_pinned() {
        let entries = entries("en");
        let speaking: Vec<_> = entries
            .iter()
            .filter(|entry| entry.supports)
            .map(|entry| entry.def.id)
            .collect();
        assert!(speaking.len() > COLUMNS);
        assert_eq!(ids(&columns(&entries, None)), speaking[..COLUMNS]);
        let pinned = *speaking.last().unwrap();
        let shown = ids(&columns(&entries, Some(pinned)));
        let mut expected = vec![pinned];
        expected.extend_from_slice(&speaking[..COLUMNS - 1]);
        assert_eq!(shown, expected);
        // Already among the first three: it moves to the front.
        let shown = ids(&columns(&entries, Some(speaking[1])));
        assert_eq!(shown, [speaking[1], speaking[0], speaking[2]]);

        // An English-only active model never displaces Mandarin's three columns.
        let mut mandarin = self::entries("zh");
        mandarin
            .iter_mut()
            .find(|entry| entry.def.id == TranscriptionModelId::ParakeetUnifiedEnglish)
            .unwrap()
            .state = State::InUse;
        assert_eq!(
            ids(&columns(
                &mandarin,
                Some(TranscriptionModelId::ParakeetUnifiedEnglish)
            )),
            [
                TranscriptionModelId::Qwen3Asr06B,
                TranscriptionModelId::Qwen3Asr17B,
                TranscriptionModelId::WhisperLargeV3Turbo,
            ]
        );
    }

    #[test]
    fn only_a_single_best_value_reads_first() {
        assert_eq!(measure(&[Some(1.0), Some(3.0), Some(2.0)]).best(), Some(1));
        assert_eq!(measure(&[Some(3.0), Some(3.0), Some(2.0)]).best(), None);
        assert_eq!(measure(&[None, Some(-2.0), None]).best(), Some(1));
        assert_eq!(measure(&[None, None]).best(), None);
    }
}
