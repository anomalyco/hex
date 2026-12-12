//! The card's inspector: the selected row whole. Where it went, when, and
//! what kind it is; its words, audio, and how long it took; a cancelled
//! dictation's warning; then all of its words (or a capture's picture over
//! them), never cut, scrolling when they're long; and its actions, the one
//! that pastes last. A dictation that was cleaned up shows its transcript
//! before processing on Raw, and pastes the one it shows.

use std::path::Path;

use rune::{Cursor, El, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ScrollBar, SegmentedControl};

use crate::desktop::i18n::{event_age_at, tr, tr_fill};
use crate::paste::recent::{Entry, Id};
use crate::rune_ui::controls::{METRICS, Paint, PushSize};
use crate::rune_ui::list_detail::scroll_style;
use crate::rune_ui::lists::{Tone, tone_tag};
use crate::rune_ui::screenshot_thumbnail::editor::clip::duration_label;

use super::super::wheel;
use super::list::{Day, kind};
use super::{Act, CARD_W, LIST_W, Shown, Size};

static WARNING: &rune::Icon = &rune_theme_opencode::icons::WARNING_BOLD;

/// A dictation's whole text, scrolling in the inspector.
const WORDS: &str = "paste-words-scroll";
/// The inspector's text edge to text edge: a 16:10 capture fills it.
pub(in crate::rune_ui::paste_picker) const PICTURE_W: f32 = CARD_W - LIST_W - 2.0 * METRICS.row_px;
/// A taller capture (a window, a phone) is drawn this tall at most.
const PICTURE_MAX_H: f32 = 200.0;

/// The selected row, whole: what a paste would insert, and what can be done
/// with it.
pub(super) fn inspector<S: 'static>(
    shown: &Shown,
    p: Paint,
    pixels: &dyn Fn(&Path, Size) -> Option<rune::Pixels>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let pane = col()
        .key("paste-preview")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .padding(METRICS.row_px)
        .gap(12.0);
    // Only cancelled rows: nothing is selected until one is chosen.
    let Some(entry) = view.rows.get(view.cursor) else {
        return pane;
    };
    let raw = view
        .raw
        .then_some(entry.detail.raw_text.as_deref())
        .flatten();
    let words = raw.unwrap_or(&entry.detail.text);
    let warning = entry.row.cancelled.then(|| cancelled(p));
    let body = match &entry.row.id {
        Id::Capture(_) => {
            let said = (!words.is_empty()).then(|| {
                text(words.to_owned())
                    .key("paste-words")
                    .font(p.k.ty.body)
                    .color(p.text())
                    .wrap()
                    .max_lines(3)
            });
            col()
                .key("paste-capture")
                .gap(12.0)
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .children(picture(p, entry, pixels, act))
                .children(said)
        }
        // The whole text; one longer than the pane scrolls.
        Id::Dictation(_) => {
            let viewport = col()
                .key(WORDS)
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                });
            wheel::vertical::<S>(viewport, WORDS)
                .child(
                    text(words.to_owned())
                        .key("paste-words")
                        .font(p.k.ty.body)
                        .color(p.text())
                        .wrap()
                        .pr(METRICS.row_px),
                )
                .scroll_bar_styled(scroll_style(p.k).always_visible())
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
        }
    };
    pane.child(header(shown, p, entry, words))
        .children(warning)
        .child(body)
        .child(actions(shown, p, entry, act))
}

/// Where the row went (or what it is), when, what History knows of it, and
/// its kind.
fn header(shown: &Shown, p: Paint, entry: &Entry, words: &str) -> El {
    let at = entry.row.ready_at;
    let when = format!(
        "{} · {}",
        Day::of(at, shown.now).label(),
        event_age_at(at, shown.now)
    );
    // Where it went; else what it is, the tag beside saying whether it was
    // cancelled.
    let who = entry.detail.application.clone().unwrap_or_else(|| {
        match &entry.row.id {
            Id::Capture(_) => tr("Annotation"),
            Id::Dictation(_) => tr("Dictation"),
        }
        .to_owned()
    });
    let tone = match &entry.row.id {
        Id::Capture(_) => Tone::Accent,
        Id::Dictation(_) if entry.row.cancelled => Tone::Warning,
        Id::Dictation(_) => Tone::Neutral,
    };
    row()
        .key("paste-head")
        .gap(8.0)
        .center_y()
        .child(
            col()
                .key("who")
                .gap(2.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(who)
                        .key("paste-app")
                        .font(p.strong())
                        .color(p.text())
                        .truncate(),
                )
                .child(
                    text(when)
                        .key("paste-when")
                        .font(p.tabular(p.meta()))
                        .color(p.faint())
                        .truncate(),
                )
                .children(stats(p, entry, words)),
        )
        .child(tone_tag(p, "paste-kind", kind(entry), tone).self_start())
}

/// What History knows of the row, as one quiet line under when: its words,
/// how long it ran, and how long it took to become text.
fn stats(p: Paint, entry: &Entry, words: &str) -> Option<El> {
    let detail = &entry.detail;
    let count = words.split_whitespace().count();
    let count = (count > 0).then(|| {
        if count == 1 {
            tr("1 word").to_owned()
        } else {
            tr_fill("{} words", &count.to_string())
        }
    });
    let length = (detail.duration_ms > 0).then(|| match &entry.row.id {
        Id::Capture(_) => duration_label(detail.duration_ms),
        Id::Dictation(_) => tr_fill("{} audio", &duration_label(detail.duration_ms)),
    });
    let latency = (detail.latency_ms > 0)
        .then(|| format!("{} {}", tr("Latency"), latency_label(detail.latency_ms)));
    let line = [count, length, latency]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    (!line.is_empty()).then(|| {
        text(line)
            .key("paste-stats")
            .font(p.tabular(p.meta()))
            .color(p.faint())
            .truncate()
    })
}

/// Milliseconds under a second, else seconds to a tenth.
fn latency_label(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1_000.0)
    }
}

/// A cancelled dictation's warning: it was never pasted. A soft wash and
/// the warning glyph carry the tone; the words stay body ink, so they read
/// in either appearance.
fn cancelled(p: Paint) -> El {
    let warning = &p.k.c.warning;
    row()
        .key("paste-cancelled")
        .role("status")
        .label(tr("Cancelled, so never pasted. Hex kept the words."))
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(warning.bg)
        .child(
            icon(WARNING, METRICS.icon)
                .color(warning.icon)
                .a11y_hidden(),
        )
        .child(
            text(tr("Cancelled, so never pasted. Hex kept the words."))
                .font(p.description())
                .color(p.text())
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .a11y_hidden(),
        )
}

/// A capture's picture, whole and never cropped: as wide as the
/// inspector's text, or narrower when that would make it too tall. A press
/// opens it in the editor.
fn picture<S: 'static>(
    p: Paint,
    entry: &Entry,
    pixels: &dyn Fn(&Path, Size) -> Option<rune::Pixels>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> Option<El> {
    let c = &p.k.c;
    let path = entry.detail.picture.as_deref()?;
    let loaded = pixels(path, Size::Preview);
    let ratio = loaded.as_ref().map_or(1.6, |picture| {
        let (w, h) = picture.size();
        w as f32 / h.max(1) as f32
    });
    let (w, h) = if PICTURE_W / ratio <= PICTURE_MAX_H {
        (PICTURE_W, PICTURE_W / ratio)
    } else {
        (PICTURE_MAX_H * ratio, PICTURE_MAX_H)
    };
    let mut frame = el()
        .key("paste-picture")
        .role("button")
        .label(tr("Open in Editor"))
        .size(w, h)
        .radius(p.k.radius.md)
        .fill(c.layer_01)
        .clip_soft(0.0);
    if let Some(picture) = &loaded {
        frame = frame.pixels_fit(picture, SurfaceFit::Fit);
    }
    let id = entry.row.id.clone();
    Some(
        frame
            .child(
                el().absolute(0.0, 0.0)
                    .size(w, h)
                    .radius(p.k.radius.md)
                    .border(p.hair, c.border_weak),
            )
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Open(id.clone()), tx)),
    )
}

/// Which text shows, for a dictation that was cleaned up, then the
/// actions: Copy, and Paste last, each with its key.
fn actions<S: 'static>(
    shown: &Shown,
    p: Paint,
    entry: &Entry,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let keyed = |label: &'static str, key: &'static str| {
        move |font, ink: rune::Color| {
            row()
                .gap(6.0)
                .center_y()
                .child(text(label).font(font).color(ink))
                .child(text(key).font(font).color(ink.alpha(0.6)))
        }
    };
    let version = entry.detail.raw_text.is_some().then(|| {
        let raw = shown.view.raw;
        SegmentedControl::new(&[tr("Cleaned"), tr("Raw")], Some(usize::from(raw)))
            .label(tr("Text"))
            .fit()
            .on_pick(move |s: &mut S, i, tx| act(s, Act::Raw(i == 1), tx))
            .build(p.k)
            .key("paste-version")
    });
    let id = entry.row.id.clone();
    let open = matches!(id, Id::Capture(_)).then(|| {
        let id = id.clone();
        Button::new(tr("Open in Editor"))
            .variant(ButtonVariant::Neutral)
            .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Open(id.clone()), tx))
            .build_push(p.k)
            .key("paste-open")
    });
    let at = shown.view.cursor;
    let copy = Button::new(tr("Copy"))
        .variant(ButtonVariant::Neutral)
        .label_with(keyed(tr("Copy"), "⌘C"))
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Copy(at), tx))
        .build_push(p.k)
        .key("paste-copy");
    let paste = Button::new(tr("Paste"))
        .variant(ButtonVariant::Contrast)
        .label_with(keyed(tr("Paste"), "↵"))
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Paste(id.clone()), tx))
        .build_push(p.k)
        .key("paste-commit");
    row()
        .key("paste-actions")
        .gap(8.0)
        .center_y()
        .children(version)
        .child(el().grow(1.0))
        .children(open)
        .child(copy)
        .child(paste)
}

#[cfg(test)]
mod tests {
    use super::latency_label;

    #[test]
    fn latency_reads_in_milliseconds_then_tenths_of_a_second() {
        assert_eq!(latency_label(640), "640 ms");
        assert_eq!(latency_label(1_240), "1.2 s");
    }
}
