//! The translation result card: the source and target languages over the
//! original and its translation, with Play/Stop, Copy, and Close. It is a
//! compact floating shell like the Paste Last picker, centred over a clear
//! layer that closes it when pressed outside.

use rune::{Anim, El, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, METRICS, ModalWidth, Paint, PushSize};
use crate::rune_ui::glass;
use crate::rune_ui::list_detail::fit_scroll_body;
use crate::translate::ResultView;

static LANGUAGES: &rune::Icon = &crate::rune_ui::icons::LANGUAGES;
static PLAY: &rune::Icon = &crate::rune_ui::icons::PLAY;
static STOP: &rune::Icon = &rune_theme_opencode::icons::STOP;
static COPY: &rune::Icon = &rune_theme_opencode::icons::OUTLINE_COPY;
static CHECK: &rune::Icon = &rune_theme_opencode::icons::CHECK_SMALL;
static CLOSE: &rune::Icon = &rune_theme_opencode::icons::CLOSE_SMALL;

/// The card's width: the narrow modal width, so its line length stays compact.
pub(super) const CARD_W: f32 = ModalWidth::Narrow.px();
/// A long original and translation scroll inside the card past this height.
pub(super) const CARD_MAX_H: f32 = 520.0;
/// Between the original, the translation, and a status line.
const BLOCK_GAP: f32 = 12.0;
/// Between a block's small label and its words.
const LABEL_GAP: f32 = 4.0;
/// Between two actions.
const ACTION_GAP: f32 = METRICS.label_gap;

/// What a press on the card asks of its owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Act {
    /// A press outside the card or on Close.
    Dismiss,
    /// Play or stop the spoken translation.
    ToggleSpeech,
    /// Copy the translation to the clipboard.
    Copy,
}

/// What the card draws.
pub(super) struct Shown<'a> {
    pub view: &'a ResultView,
    /// Whether the translation was just copied and the button says Copied.
    pub copied: bool,
}

/// The whole overlay: the card centred over a clear layer that closes the
/// result when pressed outside it.
pub(super) fn stage<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    col()
        .key("translate-stage")
        .role("none")
        .w_full()
        .h_full()
        .center()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .hit()
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Dismiss, tx))
        .child(card(shown, p, act))
}

/// The card itself. A press inside it never reaches the closing layer.
pub(super) fn card<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let c = &p.k.c;
    let hair = || el().w_full().h(p.hair).fill(c.border_weak).a11y_hidden();
    let mut panel = col()
        .key("translate-card")
        .role("dialog")
        .label(tr("Translate"))
        .w(CARD_W)
        .max_h(CARD_MAX_H)
        .radius(CAPSULE.radius)
        // Children sit inside the border, so their fills never paint over it.
        .padding(p.hair)
        .clip_soft(0.0)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .hit()
        // Presses inside the card stay inside.
        .on_press(|_: &mut S| {})
        .child(header(shown, p, act))
        .child(hair())
        .child(body(shown, p))
        .child(hair())
        .child(footer(shown, p, act));
    if glass::on() {
        return glass::shell(panel, glass::Lift::Card);
    }
    panel = panel.fill(c.bg_base).border(p.hair, c.border_base);
    for shadow in &p.k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    panel
}

/// The language pair, with the round close control at the end.
fn header<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let pair = format!("{} → {}", view.source, view.target);
    let close = IconButton::new(CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .label(tr("Close"))
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Dismiss, tx))
        .build(p.k)
        .key("translate-close")
        .radius(CAPSULE.inner(CAPSULE.button_inset));
    row()
        .key("translate-head")
        .h(CAPSULE.header_h)
        .pl(METRICS.row_px)
        .pr(CAPSULE.button_inset)
        .gap(METRICS.label_gap)
        .center_y()
        .child(
            icon(LANGUAGES, METRICS.icon)
                .key("translate-mark")
                .color(p.muted())
                .a11y_hidden(),
        )
        .child(
            text(pair)
                .key("translate-pair")
                .font(p.strong())
                .color(p.text())
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(close)
}

/// The original, the translation, and any status or error, in one scrolling
/// body that hugs short words and scrolls when the card reaches its height.
fn body(shown: &Shown, p: Paint) -> El {
    let view = shown.view;
    let mut blocks = col()
        .key("translate-content")
        .w_full()
        .px(METRICS.row_px)
        .py(BLOCK_GAP)
        .gap(BLOCK_GAP);
    if !view.original.is_empty() {
        blocks = blocks.child(
            col()
                .key("translate-original")
                .w_full()
                .gap(LABEL_GAP)
                .child(
                    text(tr("Original"))
                        .key("translate-original-label")
                        .font(p.k.ty.small_medium)
                        .color(p.muted()),
                )
                .child(
                    text(view.original.clone())
                        .key("translate-original-text")
                        .font(p.row_title())
                        .color(p.muted())
                        .wrap(),
                ),
        );
    }
    if !view.translation.is_empty() {
        blocks = blocks.child(
            text(view.translation.clone())
                .key("translate-translation")
                .font(p.k.ty.body)
                .color(p.text())
                .wrap(),
        );
    }
    if !view.message.is_empty() {
        blocks = blocks.child(
            text(view.message.clone())
                .key("translate-message")
                .role("status")
                .font(p.description())
                .color(p.muted())
                .wrap(),
        );
    }
    fit_scroll_body(p.k, "translate-body", blocks).w_full()
}

/// Play/Stop for the spoken translation and Copy for the translation.
fn footer<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let has_translation = !view.translation.is_empty();
    let can_speak = has_translation && !view.voice_unavailable;
    let speaking = view.speaking;
    let speak = Button::new(if speaking { tr("Stop") } else { tr("Play") })
        .icon(if speaking { STOP } else { PLAY })
        .variant(ButtonVariant::Neutral)
        .help(if view.voice_unavailable {
            tr("No voice available for this language.")
        } else {
            tr("Speak translation")
        })
        .disabled(!can_speak)
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::ToggleSpeech, tx))
        .build_push(p.k)
        .key("translate-speak");
    let copied = shown.copied;
    let copy = Button::new(if copied { tr("Copied") } else { tr("Copy") })
        .icon(if copied { CHECK } else { COPY })
        .variant(if copied {
            ButtonVariant::Neutral
        } else {
            ButtonVariant::Contrast
        })
        .disabled(!has_translation)
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, Act::Copy, tx))
        .build_push(p.k)
        .key("translate-copy");
    row()
        .key("translate-actions")
        .pl(METRICS.row_px)
        .pr(CAPSULE.button_inset)
        .py(CAPSULE.button_inset)
        .gap(ACTION_GAP)
        .center_y()
        .child(speak)
        .child(el().key("translate-spacer").grow(1.0))
        .child(copy)
}

/// A fixed result with no handlers, for scenes and previews.
pub(super) fn scene(result: &ResultView, p: Paint) -> El {
    stage(
        &Shown {
            view: result,
            copied: false,
        },
        p,
        |_: &mut crate::rune_ui::Ui, _: Act, _: &mut Tx| {},
    )
}
