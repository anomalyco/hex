use rune::{Drag, Phase};

use super::{Editor, El, Paint, Redaction, Style, Tx, el, row, text, tr};

const TRACK: &str = "annotation-effect-slider";
const WIDTH: f32 = 108.0;
const KNOB: f32 = 12.0;

#[derive(Clone, Copy)]
struct Range {
    dim: bool,
    min: u8,
    max: u8,
    value: u8,
}

impl Range {
    fn new(dim: bool, value: u8) -> Self {
        let (min, max) = if dim { (0, 95) } else { (1, 100) };
        Self {
            dim,
            min,
            max,
            value: value.clamp(min, max),
        }
    }

    fn fraction(self) -> f32 {
        f32::from(self.value - self.min) / f32::from(self.max - self.min)
    }

    fn at(self, position: f32) -> u8 {
        self.min + (position.clamp(0.0, 1.0) * f32::from(self.max - self.min)).round() as u8
    }

    fn set(self, s: &mut Editor, value: u8) {
        let value = value.clamp(self.min, self.max);
        if self.dim {
            s.set_dim(value);
        } else {
            s.set_style(Style {
                strength: value,
                ..s.active_style()
            });
        }
    }

    fn step(self, s: &mut Editor, delta: i32) {
        let next = i32::from(self.value).saturating_add(delta);
        self.set(s, next.clamp(self.min.into(), self.max.into()) as u8);
    }
}

fn range(s: &Editor, dim: bool) -> Range {
    Range::new(
        dim,
        if dim {
            s.model.dim
        } else {
            s.active_style().strength
        },
    )
}

fn label(dim: bool) -> &'static str {
    if dim {
        tr("Dim outside")
    } else {
        tr("Intensity")
    }
}

struct Metrics {
    label: Option<f32>,
    value: f32,
}

impl Metrics {
    fn new(p: Paint, dim: bool) -> Self {
        let value = if dim { "95%" } else { "100" };
        Self {
            label: (!dim).then(|| {
                rune::text::measure(label(dim), &[], p.meta(), None)
                    .0
                    .ceil()
            }),
            value: rune::text::measure(value, &[], p.tabular(p.meta()), None)
                .0
                .ceil(),
        }
    }

    fn width(&self) -> f32 {
        self.label.map_or(0.0, |w| w + super::GAP) + WIDTH + super::GAP + self.value
    }
}

pub(super) fn ideal_width(p: Paint, dim: bool) -> f32 {
    Metrics::new(p, dim).width()
}

pub(super) fn control(p: Paint, s: &Editor, dim: bool, available: f32) -> El {
    let r = range(s, dim);
    let label = label(dim);
    let help = if dim {
        label
    } else {
        match s.active_style().redaction {
            Redaction::Pixelate => tr("Block size"),
            Redaction::Secure => tr("Diffusion"),
            Redaction::Smooth => tr("Blur radius"),
            Redaction::Black => label,
        }
    };
    let display = if dim {
        format!("{}%", r.value)
    } else {
        r.value.to_string()
    };
    let metrics = Metrics::new(p, dim);
    let label_width = metrics.label.filter(|_| available >= metrics.width());
    let fixed = metrics.value + super::GAP + label_width.map_or(0.0, |w| w + super::GAP);
    let width = (available - fixed).clamp(64.0, WIDTH);
    let offset = (width - KNOB) * r.fraction();
    let track = row()
        .key(TRACK)
        .size(width, super::ITEM_HEIGHT)
        .center_y()
        .role("slider")
        .label(label)
        .help(help)
        .focusable(true)
        .focus_ring(2.0, 0.0, p.k.c.border_focus)
        .range_value(r.value.into(), r.min.into(), r.max.into())
        .a11y_value(display.clone())
        .range_step(1.0)
        .on_step(move |s: &mut Editor, delta, _| {
            range(s, dim).step(s, delta);
        })
        .on_step_limit(move |s: &mut Editor, end, _| {
            let current = range(s, dim);
            current.set(s, if end { current.max } else { current.min });
        })
        .on_set_value(move |s: &mut Editor, value, _| {
            range(s, dim).set(s, value.round() as u8);
        })
        .on_drag(move |s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if d.phase == Phase::Down {
                s.close_format();
                s.keys();
                tx.focus(TRACK, false);
                d.data = r.fraction();
                s.begin_adjust();
            }
            let position = if d.cancelled() {
                d.data
            } else {
                (d.x - KNOB / 2.0) / (d.w - KNOB).max(1.0)
            };
            r.set(s, r.at(position));
            if d.phase == Phase::Up || d.cancelled() {
                s.end_adjust();
            }
        })
        .child(
            row()
                .size(width, 2.0)
                .radius(1.0)
                .fill(p.k.c.layer_03)
                .child(
                    el().size(offset + KNOB / 2.0, 2.0)
                        .radius(1.0)
                        .fill(p.text()),
                )
                .a11y_hidden(),
        )
        .child(
            el().absolute(offset, (super::ITEM_HEIGHT - KNOB) * 0.5)
                .size(KNOB, KNOB)
                .radius(KNOB / 2.0)
                .fill(p.k.c.knob)
                .border(p.hair, p.k.c.border_strong)
                .a11y_hidden(),
        );
    row()
        .key("annotation-effect")
        .size(fixed + width, super::ITEM_HEIGHT)
        .center_y()
        .gap(super::GAP)
        .children(label_width.map(|w| {
            text(label)
                .font(p.meta())
                .color(p.muted())
                .w(w)
                .single_line()
                .a11y_hidden()
        }))
        .child(track)
        .child(
            text(display)
                .font(p.tabular(p.meta()))
                .color(p.text())
                .w(metrics.value)
                .single_line()
                .a11y_hidden(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_reserves_only_track_gap_and_percentage() {
        let metrics = Metrics::new(Paint::new(false, 1.0), true);
        assert!(metrics.label.is_none());
        assert_eq!(metrics.width(), WIDTH + super::super::GAP + metrics.value);
    }

    #[test]
    fn consecutive_steps_read_live_values_and_clamp() {
        let mut editor = Editor::default();
        editor.set_dim(90);
        for delta in [1, 1, -10] {
            range(&editor, true).step(&mut editor, delta);
        }
        assert_eq!(editor.model.dim, 82);
        range(&editor, true).step(&mut editor, i32::MAX);
        assert_eq!(editor.model.dim, 95);
        range(&editor, true).step(&mut editor, i32::MIN);
        assert_eq!(editor.model.dim, 0);
    }

    #[test]
    fn slider_clamps_and_preserves_every_value_on_cancel() {
        for (dim, min, max) in [(false, 1, 100), (true, 0, 95)] {
            for value in min..=max {
                let r = Range::new(dim, value);
                assert_eq!(r.at(-1.0), min);
                assert_eq!(r.at(1.5), max);
                assert_eq!(r.at(r.fraction()), value);
            }
        }
    }
}
