//! Pieces the list-and-detail panes (Meetings) and the OS-only Settings rows
//! share: list rows and group labels, the detail header and facts, tinted
//! status tags, and the permission control.

use std::sync::LazyLock;

use rune::{
    Beat, Color, Easing, Edge, El, Sequence, Shadow, Spring, SpringPair, Transition, Tx, col, el,
    row, text,
};

use super::Ui;
use super::controls::{
    self, ButtonKind, DESCRIPTION, METRICS, Paint, PushSize, pulsing_dot, status_dot,
};
use crate::desktop::i18n::tr;

/// A [`list_row`]'s text inset.
const LIST_ROW_PX: f32 = 10.0;
static CLOSE: &rune::Icon = &rune_theme_opencode::icons::CLOSE;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

impl Tone {
    /// The tinted fill, border, and ink this tone paints.
    fn colors(self, p: Paint) -> (Color, Color, Color) {
        let c = &p.k.c;
        let state = match self {
            Self::Neutral => return (c.layer_02, c.border_base, c.text_muted),
            Self::Accent => &c.info,
            Self::Success => &c.success,
            Self::Warning => &c.warning,
            Self::Danger => &c.danger,
        };
        (state.bg, state.border, state.fg)
    }
}

/// A row's leading mark that isn't a line icon (a step's number, an app's
/// icon, a status dot), in the column an `icon_row`'s icon takes, so the
/// copy after it starts where every icon row's title does. A mark is at
/// most `icon_lead` wide; leave the row no gap after it.
pub(super) fn lead_mark(mark: El) -> El {
    // Match the 20 pt first line, including on a two-line step.
    row()
        .key("mark")
        .w(METRICS.icon_lead)
        .min_w(METRICS.icon_lead)
        .h(STEP_BADGE)
        .self_start()
        .center_y()
        .child(mark)
}

/// A small tinted status label, never pressable.
pub(super) fn tone_tag(p: Paint, key: &str, label: &str, tone: Tone) -> El {
    let (fill, border, ink) = tone.colors(p);
    row()
        .key(key)
        .role("status")
        .label(label)
        .h(18.0)
        .px(6.0)
        .gap(4.0)
        .center()
        .radius(p.k.radius.xs)
        .fill(fill)
        .border(0.5, border)
        .child(
            text(label)
                .key("label")
                .font(p.k.ty.small_medium.lh(12.0))
                .color(ink),
        )
}

/// The Lab tag on a row a lab adds. Under Labs › New settings window it is
/// the Figma Badge: 16 pt tall, 4 pt in, layer-04 fill, base text, no border.
pub(super) fn lab_tag(p: Paint) -> El {
    if !p.rows_v2 {
        return tone_tag(p, "lab", tr("Lab"), Tone::Accent);
    }
    let label = tr("Lab");
    row()
        .key("lab")
        .role("status")
        .label(label)
        .h(16.0)
        .px(4.0)
        .center()
        .radius(p.k.radius.sm)
        .fill(p.k.c.layer_04)
        .child(
            text(label)
                .key("label")
                .font(p.k.ty.small_medium.lh(16.0))
                .color(p.k.c.text_base),
        )
}

/// A [`status_pill`]'s height.
pub(super) const PILL_H: f32 = 20.0;
/// A [`status_pill`]'s dot.
const PILL_DOT: f32 = 6.0;

/// A status pill reports a live state (Recording). Its dot carries the
/// colour; the label stays readable against each tone's background.
pub(super) fn status_pill(p: Paint, key: &str, label: &str, tone: Tone) -> El {
    let (fill, _, ink) = tone.colors(p);
    row()
        .key(key)
        .role("status")
        .label(label)
        .h(PILL_H)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(PILL_H / 2.0)
        .fill(fill)
        .child(
            el().key("dot")
                .size(PILL_DOT, PILL_DOT)
                .radius(PILL_DOT / 2.0)
                .fill(ink)
                .a11y_hidden(),
        )
        .child(
            text(label)
                .key("label")
                .font(p.k.ty.small_medium)
                .color(p.text()),
        )
}

/// A list's group heading (a task, a day).
pub(super) fn group_label(p: Paint, key: &str, label: &str, first: bool) -> El {
    text(label)
        .key(key)
        .role("heading")
        .level(3)
        .font(p.k.ty.small_medium)
        .color(p.muted())
        .px(LIST_ROW_PX)
        .pt(group_label_top(first))
        .pb(GROUP_LABEL_BOTTOM)
}

const GROUP_LABEL_BOTTOM: f32 = 6.0;

fn group_label_top(first: bool) -> f32 {
    if first { 4.0 } else { 16.0 }
}

/// A source list, as in a native sidebar: Tab enters at the selected row,
/// Up and Down select as they move, and typing selects a row by its name.
pub(super) fn source_list(list: El) -> El {
    list.role("list").focus_group().focus_follows()
}

/// A row of a [`source_list`]. It draws no focus ring: focus follows the
/// selection, so the selected fill shows where focus is, as in a native
/// sidebar.
pub(super) fn source_item(item: El, selected: bool) -> El {
    item.focusable(true).focus_selected(selected)
}

/// Selects a list row as fast as it can: on mouse-down, as the sidebar does,
/// with nothing animated. `press_on_down` fires `on_press` once on pointer
/// down (suppressing release activation while letting touch scrolls cancel a
/// tap), and keyboard activation (Space, Enter, and the arrows in a
/// [`source_list`]) runs through the same `on_press`.
pub(super) fn select_at_once(row: El, selected: bool, select: impl Fn(&mut Ui) + 'static) -> El {
    row.press_on_down()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            if !selected {
                tx.instant();
                select(ui);
            }
        })
}

/// A selectable list row: title (with trailing pieces) over a meta line,
/// after `leading` (a check column) when given.
#[allow(clippy::too_many_arguments)]
pub(super) fn list_row(
    p: Paint,
    key: &str,
    leading: Option<El>,
    title: &str,
    trailing: Vec<El>,
    meta: &str,
    selected: bool,
    select: impl Fn(&mut Ui) + 'static,
) -> El {
    let c = &p.k.c;
    let lines = col()
        .gap(tune!(p, list_gap, 2.0))
        .child(
            row()
                .key("top")
                .gap(8.0)
                .center_y()
                .child(
                    text(title)
                        .key("title")
                        .font(tune!(p, list_font, row_type, p.item_title(selected)))
                        .color(p.text())
                        .grow(1.0)
                        .shrink()
                        .truncate()
                        .a11y_hidden(),
                )
                .children(trailing),
        )
        .child(
            text(meta)
                .key("meta")
                .font(p.k.ty.small)
                .color(p.muted())
                .truncate()
                .a11y_hidden(),
        );
    let item = match leading {
        Some(leading) => row()
            .gap(8.0)
            .center_y()
            .child(leading)
            .child(lines.key("lines").grow(1.0).shrink()),
        None => lines,
    };
    // Named by its title and described by its meta line; the texts that
    // show them stay out of the tree.
    let mut item = pickable!(ListRow, item)
        .key(key)
        .role("listitem")
        .label(title)
        .description(meta)
        .min_h(tune!(p, list_h, METRICS.item_h))
        .px(tune!(p, list_px, LIST_ROW_PX))
        .py(list_padding(p))
        .radius(tune!(p, list_radius, corner, p.k.radius.md))
        .hover(c.hover);
    if selected {
        item = item.fill(p.selection());
    }
    source_item(select_at_once(item, selected, select), selected)
}

/// Keep both lines centered as the row gets denser or taller.
pub(super) fn list_padding(_p: Paint) -> f32 {
    let height = tune!(_p, list_h, METRICS.item_h);
    let gap = tune!(_p, list_gap, 2.0);
    (8.0 + (height - METRICS.item_h - (gap - 2.0)) / 2.0).max(0.0)
}

/// A quiet message in a list or detail (empty, no matches, failed load).
pub(super) fn message(p: Paint, key: &str, title: &str, detail: Option<&str>) -> El {
    col()
        .key(key)
        .px(LIST_ROW_PX)
        .py(24.0)
        .gap(4.0)
        .child(
            text(title)
                .key("title")
                .font(p.k.ty.ui)
                .color(p.muted())
                .wrap(),
        )
        .children(detail.map(|detail| {
            text(detail)
                .key("detail")
                .font(DESCRIPTION)
                .color(p.danger())
                .wrap()
        }))
}

/// An error or warning title and its detail, as a tinted panel.
pub(super) fn error_panel(p: Paint, key: &str, title: &str, detail: &str, tone: Tone) -> El {
    let (fill, border, ink) = tone.colors(p);
    col()
        .key(key)
        .px(12.0)
        .py(8.0)
        .gap(2.0)
        .radius(p.k.radius.md)
        .fill(fill)
        .border(0.5, border)
        .child(text(title).key("title").font(p.k.ty.ui_medium).color(ink))
        .child(
            text(detail)
                .key("detail")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
}

/// An [`error_panel`] with a close button, for an error that stays until the
/// user dismisses it.
pub(super) fn dismissible_error_panel(
    p: Paint,
    key: &str,
    title: &str,
    detail: &str,
    dismiss: impl Fn(&mut Ui) + 'static,
) -> El {
    let d = &p.k.c.danger;
    row()
        .key(key)
        .pl(12.0)
        .pr(6.0)
        .py(6.0)
        .gap(8.0)
        .radius(p.k.radius.md)
        .fill(d.bg)
        .border(0.5, d.border)
        .child(
            col()
                .key("message")
                .grow(1.0)
                .shrink()
                .py(4.0)
                .gap(2.0)
                .child(text(title).key("title").font(p.k.ty.ui_medium).color(d.fg))
                .child(
                    text(detail)
                        .key("detail")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap(),
                ),
        )
        .child(
            rune_kit::IconButton::new(CLOSE)
                .variant(rune_kit::IconButtonVariant::Ghost)
                .label(tr("Close"))
                .on_press(dismiss)
                .build(p.k)
                .key("dismiss"),
        )
}

/// The list column and the detail beside it, split by a hairline. Under
/// refined navigation a full-width top rule caps both columns so the
/// vertical divider meets it in a T-junction.
pub(super) fn split(p: Paint, key: &str, width: f32, list: El, detail: El) -> El {
    let column = col()
        .key("list-column")
        .w(width)
        .h_full()
        .px(super::controls::page_or_hang(p))
        .child(list);
    let rule = el()
        .key("rule")
        .w(p.hair)
        .h_full()
        .fill(p.k.c.border_weak)
        .a11y_hidden();
    if p.refined {
        return col()
            .key(key)
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                el().key("split-top-rule")
                    .w_full()
                    .h(p.hair)
                    .fill(p.k.c.border_weak)
                    .a11y_hidden(),
            )
            .child(
                row()
                    .key("split")
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0)
                    .child(column)
                    .child(rule)
                    .child(detail),
            );
    }
    row()
        .key(key)
        .grow(1.0)
        .shrink()
        .child(column)
        .child(rule)
        .child(detail)
}

pub(super) fn placeholder(p: Paint, key: &str, copy: &str) -> El {
    col().key(key).grow(1.0).shrink().center().child(
        text(copy)
            .key("placeholder")
            .font(p.k.ty.ui)
            .color(p.muted())
            .align(rune::Align::Center)
            .wrap()
            .w(METRICS.copy_w),
    )
}

/// The detail's title block: the title (or a rename field), a line of tags
/// and meta, and the actions on the right.
pub(super) fn detail_header(title: El, meta: Vec<El>, actions: Vec<El>) -> El {
    row()
        .key("detail-header")
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .key("title")
                .grow(1.0)
                .shrink()
                .min_w(160.0)
                .gap(4.0)
                .child(title)
                .child(row().key("meta").gap(8.0).center_y().children(meta)),
        )
        .child(row().key("actions").gap(8.0).center_y().children(actions))
}

pub(super) fn detail_title(p: Paint, title: &str) -> El {
    text(title)
        .key("detail-title")
        .font(p.k.ty.body_medium)
        .color(p.text())
        .wrap()
}

pub(super) fn section_label(p: Paint, key: &str, label: &str) -> El {
    text(label).key(key).font(p.k.ty.small).color(p.muted())
}

/// A label and its value, side by side.
pub(super) fn fact(p: Paint, key: &str, label: &str, value: &str) -> El {
    row()
        .key(key)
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
        )
}

/// How a permission's control reads, everywhere Hex asks for one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PermissionControl {
    Allow,
    /// Asked: macOS's prompt or System Settings is up; Allow opens it again.
    Waiting,
    /// Returned from System Settings still untrusted: resets stale TCC
    /// entries and reopens the prompt and guide.
    Stale,
    /// Returned from System Settings still untrusted where only a restart can
    /// see the grant (macOS 27.3's post-event preflight), so nothing is reset.
    Restart,
    Allowed,
}

/// A grant's first beat, the gather: the control dips to `DIP` while the
/// pill's chrome drains and the waiting dot contracts to a point. Every
/// layout move rides this spring and lands inside the beat, so nothing that
/// snaps to pixels is still creeping when the control comes to rest.
const GATHER: Spring = Spring::new(0.16, 0.0);
const GATHER_SECS: f64 = 0.14;
const DIP: f32 = 0.94;
/// The second beat, the release: the control springs back to full size as
/// the check draws on and "ed" wipes in.
const RELEASE: Spring = Spring::new(0.3, 0.2);
/// Long enough for `RELEASE` to come within a hundredth of a point of rest,
/// so the sequence's last keyframe is no step.
const RELEASE_SECS: f64 = 0.45;
const DRAW: Spring = Spring::new(0.42, 0.0);
const SUFFIX: Spring = Spring::new(0.4, 0.0);
/// The label's colour, green by the time "ed" has arrived.
const INK: Spring = Spring::new(0.3, 0.0);
/// The check and "ed" stay hidden through the gather (masks can't wait, so
/// their wipes start with it), then appear quickly: the dot has gone.
const APPEAR: &[Beat] = &[
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.1).opacity(0.0),
    Beat::new(0.15).opacity(1.0).easing(Easing::EASE_OUT),
];
/// The Allow button's padding, which Allowed keeps on the left so "Allow"
/// keeps its place in the pill and "ed" follows it.
const PILL_PADDING: f32 = 9.0;
/// The check's ink inside its 16-point icon: OpenCode's `check-small` path
/// (6.5,6.5)–(13.5,13.5) of 20, scaled to 16, plus the stroke's half-width.
const CHECK_INK: [f32; 4] = [4.6, 4.6, 6.8, 6.8];
/// Where the stroke starts, the point the waiting dot contracts into.
const CHECK_START: [f32; 2] = [5.2, 9.15];
/// The icon's place in its 9-point mark; the ink overhangs into the gap.
const CHECK_X: f32 = 4.0;

/// The one control every permission uses, in the tour and in Settings:
/// Allow, a pulsing dot while macOS is asked, then a green Allowed.
///
/// Every state is the same keyed button, so a grant morphs instead of
/// cross-fading, in two beats. The control gathers (dips, drains its
/// chrome, contracts the dot to the start of the check), then releases:
/// it springs back as the check draws on from that point and "ed" wipes in
/// after "Allow", whose glyphs never change.
pub(super) fn permission_control(
    p: Paint,
    key: &str,
    control: PermissionControl,
    kind: ButtonKind,
    allow: impl Fn(&mut Ui) + 'static,
) -> El {
    let (mark, gap, pill) = match control {
        PermissionControl::Allow => (
            None,
            12.0,
            row_button(p, key, tr("Allow"), kind, move |ui: &mut Ui, _| allow(ui)),
        ),
        PermissionControl::Waiting | PermissionControl::Stale => (
            Some(
                el().key("mark")
                    .size(8.0, 8.0)
                    .child(pulsing_dot(p.accent()).absolute(0.0, 0.0)),
            ),
            12.0,
            row_button(
                p,
                key,
                if control == PermissionControl::Stale {
                    tr("Still grey? Fix it")
                } else {
                    tr("Allow")
                },
                ButtonKind::Secondary,
                move |ui: &mut Ui, _| allow(ui),
            ),
        ),
        PermissionControl::Restart => (
            None,
            12.0,
            row_button(p, key, tr("Restart Hex"), kind, move |ui: &mut Ui, _| {
                allow(ui)
            }),
        ),
        PermissionControl::Allowed => (Some(check_mark(p)), 6.0, allowed_pill(p, key, kind)),
    };
    let control_row = row()
        .key(format!("{key}-control"))
        .gap(gap)
        .center_y()
        .motion(GATHER)
        .children(mark.map(El::a11y_hidden))
        .child(pill.motion(GATHER));
    if control == PermissionControl::Allowed {
        control_row.sequence(Sequence::new(grant_beats()))
    } else {
        control_row
    }
}

/// The control's scale through a grant: an eased dip, then `RELEASE`
/// baked into the sequence's last segment, which only takes easings.
fn grant_beats() -> &'static [Beat] {
    static BEATS: LazyLock<[Beat; 3]> = LazyLock::new(|| {
        static CURVE: LazyLock<Vec<[f32; 2]>> = LazyLock::new(|| {
            const STOPS: usize = 48;
            (0..=STOPS)
                .map(|i| {
                    let x = i as f32 / STOPS as f32;
                    let t = x * RELEASE_SECS as f32;
                    let y = if i == STOPS {
                        1.0
                    } else {
                        RELEASE.sample(0.0, 0.0, 1.0, t).0
                    };
                    [x, y]
                })
                .collect()
        });
        [
            Beat::new(0.0),
            Beat::new(GATHER_SECS).scale(DIP).easing(Easing::EASE_IN),
            Beat::new(GATHER_SECS + RELEASE_SECS).easing(Easing::Piecewise(&CURVE)),
        ]
    });
    &*BEATS
}

/// The check, drawn on left to right from the point the dot contracted to.
fn check_mark(p: Paint) -> El {
    let [x, y, w, h] = CHECK_INK;
    el().key("mark")
        .size(9.0, 16.0)
        .child(
            status_dot(p.success())
                .absolute(CHECK_X + CHECK_START[0], CHECK_START[1])
                .size(0.0, 0.0)
                .radius(0.0)
                .opacity(0.0)
                .motion(GATHER),
        )
        .child(
            el().key("ink")
                .absolute(CHECK_X + x, y)
                .size(w, h)
                .transition(wipe(DRAW, 3.0))
                .sequence(Sequence::new(APPEAR))
                .child(
                    rune::icon(p.k.glyph.check_small, 16.0)
                        .key("check")
                        .absolute(-x, -y)
                        .color(p.success()),
                ),
        )
}

/// A left-to-right mask reveal with a soft edge.
fn wipe(spring: Spring, feather: f32) -> Transition {
    let mut wipe = Transition::reveal(Edge::Leading).springs(SpringPair::new(spring, spring));
    for reveal in [&mut wipe.insertion.reveal, &mut wipe.removal.reveal]
        .into_iter()
        .flatten()
    {
        reveal.feather = feather;
    }
    wipe
}

/// The Allow button with its chrome faded out: the same pill, fill, and
/// shadows at zero alpha, and the label in green. It keeps the button's
/// left padding so "Allow" stays put inside it and "ed" lands right after,
/// never over it.
fn allowed_pill(p: Paint, key: &str, kind: ButtonKind) -> El {
    let k = p.k;
    let (fill, shadows) = match kind {
        ButtonKind::Primary => (k.c.bg_contrast, &k.elevation.button_contrast),
        ButtonKind::Secondary | ButtonKind::Danger => {
            (k.c.bg_button_neutral, &k.elevation.button_neutral)
        }
    };
    let font = k.ty.ui_medium;
    let ink = p.success();
    let (allow, allowed) = (tr("Allow"), tr("Allowed"));
    // Announced as the grant lands; the label says what its texts show.
    let mut pill = row()
        .key(key)
        .role("status")
        .label(allowed)
        .h(ROW_CONTROL_H)
        .pl(PILL_PADDING)
        .center_y()
        .radius(k.radius.sm)
        .fill(fill.alpha(0.0));
    for shadow in k.shadow_layers(shadows) {
        pill = pill.box_shadow(Shadow {
            color: shadow.color.alpha(0.0),
            ..shadow
        });
    }
    if kind == ButtonKind::Primary {
        pill = pill.gradient(Color::TRANSPARENT, Color::TRANSPARENT);
    }
    match allowed
        .strip_prefix(allow)
        .filter(|suffix| !suffix.is_empty())
    {
        // "Allow" stays and "ed" wipes in after it.
        Some(suffix) => pill
            .child(
                text(allow)
                    .key("label")
                    .font(font)
                    .color(ink)
                    .motion(INK)
                    .a11y_hidden(),
            )
            .child(
                text(suffix)
                    .key("suffix")
                    .font(font)
                    .color(ink)
                    .transition(wipe(SUFFIX, 2.0))
                    .sequence(Sequence::new(APPEAR))
                    .a11y_hidden(),
            ),
        // Languages whose word changes cross-fade it.
        None => pill.child(
            text(allowed)
                .key("allowed")
                .font(font)
                .color(ink)
                .a11y_hidden(),
        ),
    }
}

/// A green check and label: a granted permission or a ready model.
pub(super) fn allowed(p: Paint, key: &str, label: &str) -> El {
    row()
        .key(key)
        .gap(6.0)
        .center_y()
        .child(
            rune::icon(p.k.glyph.check_small, 16.0)
                .key("check")
                .color(p.success())
                .a11y_hidden(),
        )
        .child(
            text(label)
                .key("label")
                .font(DESCRIPTION)
                .color(p.success()),
        )
}

/// A row's controls: a push button, a borderless select, and a value that
/// opens a sheet are all this tall, so a row's action never stands taller
/// than the choice beside it.
pub(super) const ROW_CONTROL_H: f32 = 24.0;

/// A push button inside a settings or list row, [`ROW_CONTROL_H`] tall.
/// [`button`] is for a pane's header, a modal's footer, and free-standing
/// actions.
pub(super) fn row_button(
    p: Paint,
    key: &str,
    label: &str,
    kind: ButtonKind,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    if p.rows_v2 && p.k.dark && kind == ButtonKind::Primary {
        let button =
            controls::dark_primary_button(p, key, label, 24.0, 9.0, p.k.radius.sm, true, press);
        #[cfg(hex_live_knobs)]
        let button = p.action(button, true);
        return button;
    }
    let variant = match kind {
        ButtonKind::Primary => rune_kit::ButtonVariant::Contrast,
        ButtonKind::Secondary => rune_kit::ButtonVariant::Neutral,
        ButtonKind::Danger => rune_kit::ButtonVariant::Danger,
    };
    let button = rune_kit::Button::new(label)
        .variant(variant)
        .on_press(press)
        .build_small_push(p.k)
        .key(key);
    #[cfg(hex_live_knobs)]
    let button = p.action(button, true);
    button
}

/// A step's number in a small filled circle: the lead of a numbered row
/// (Output's steps, Annotate's How it works), inside [`lead_mark`].
pub(super) const STEP_BADGE: f32 = 20.0;
pub(super) fn step_badge(p: Paint, number: usize) -> El {
    row()
        .key("number")
        .size(STEP_BADGE, STEP_BADGE)
        .center()
        .radius(STEP_BADGE / 2.0)
        .fill(p.k.c.layer_02)
        .child(
            text(number.to_string())
                .key("digit")
                .font(p.k.ty.small_medium)
                .color(p.muted())
                .a11y_hidden(),
        )
}

/// The top of a feature's setup screen, shown until the feature is on: its
/// icon in a badge, what it does as a heading, and one line under it.
pub(super) fn setup_header(p: Paint, glyph: &'static rune::Icon, title: &str, hint: &str) -> El {
    col()
        .key("header")
        .center()
        .child(
            rune::el()
                .key("badge")
                .size(48.0, 48.0)
                .mb(METRICS.row_px)
                .radius(p.k.radius.lg)
                .fill(p.k.c.layer_01)
                .center()
                .child(rune::icon(glyph, 24.0).key("icon").color(p.k.c.icon_accent))
                .a11y_hidden(),
        )
        .child(
            text(title)
                .key("title")
                .role("heading")
                .level(1)
                .font(p.display())
                .color(p.text())
                .align(rune::Align::Center)
                .wrap(),
        )
        .child(
            text(hint)
                .key("hint")
                .mt(4.0)
                .font(super::controls::DESCRIPTION)
                .color(p.muted())
                .align(rune::Align::Center)
                .wrap()
                .w_full()
                .max_w(METRICS.setup_w),
        )
}

/// A secondary [`row_button`].
pub(super) fn small_button(
    p: Paint,
    key: &str,
    label: &str,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    row_button(p, key, label, ButtonKind::Secondary, press)
}

/// The × that removes one item of an editable list.
pub(super) fn remove_button(
    p: Paint,
    size: rune_kit::ControlSize,
    press: impl Fn(&mut Ui) + 'static,
) -> El {
    rune_kit::IconButton::new(CLOSE)
        .variant(rune_kit::IconButtonVariant::Ghost)
        .control_size(size)
        .label(tr("Remove"))
        .on_press(press)
        .build(p.k)
        .key("remove")
}

/// A horizontal slider: the label and value over a track you press or drag.
/// `set` gets the position from zero through one and whether the gesture
/// ended (save then, not on every move). A cancelled drag (Escape, window
/// blur) puts the value from the press back and never saves.
pub(super) fn slider(
    p: Paint,
    key: &str,
    label: &str,
    value: f32,
    display: String,
    width: f32,
    set: impl Fn(&mut Ui, f32, bool) + 'static,
) -> El {
    slider_in(p, key, label, value, display, width, set)
}

fn slider_in<S: 'static>(
    p: Paint,
    key: &str,
    label: &str,
    value: f32,
    display: String,
    width: f32,
    set: impl Fn(&mut S, f32, bool) + 'static,
) -> El {
    col()
        .key(key)
        .w(width)
        .gap(4.0)
        .child(
            row()
                .key("heading")
                .justify_between()
                .child(text(label).key("label").font(DESCRIPTION).color(p.muted()))
                .child(
                    text(display.clone())
                        .key("value")
                        .font(p.tabular(p.description()))
                        .color(p.muted()),
                )
                // The slider reads its name and value.
                .a11y_hidden(),
        )
        .child(slider_track(p, label, value, display, width, set))
}

/// A [`slider`] for a row that already names it: the track with the value
/// after it, and no heading.
pub(super) fn inline_slider(
    p: Paint,
    key: &str,
    label: &str,
    value: f32,
    display: String,
    width: f32,
    set: impl Fn(&mut Ui, f32, bool) + 'static,
) -> El {
    row()
        .key(key)
        .center_y()
        .gap(8.0)
        .child(slider_track(p, label, value, display.clone(), width, set))
        .child(
            row()
                .key("value")
                .w(36.0)
                .justify_end()
                .a11y_hidden()
                .child(
                    text(display)
                        .font(p.tabular(p.description()))
                        .color(p.muted()),
                ),
        )
}

fn slider_track<S: 'static>(
    p: Paint,
    label: &str,
    value: f32,
    display: String,
    width: f32,
    set: impl Fn(&mut S, f32, bool) + 'static,
) -> El {
    let c = &p.k.c;
    let value = value.clamp(0.0, 1.0);
    let knob = 14.0;
    row()
        .key("track")
        .role("slider")
        // Find can focus the track without starting a drag or committing a value.
        .focusable(true)
        .tab_index(-1)
        .label(label)
        .range_value(f64::from(value), 0.0, 1.0)
        .a11y_value(display.clone())
        .w(width)
        .h(22.0)
        .center_y()
        .on_drag(move |ui: &mut S, drag: &mut rune::Drag, _: &mut rune::Tx| {
            if drag.phase == rune::Phase::Down {
                drag.data = value;
            }
            if drag.cancelled() {
                set(ui, drag.data, false);
                return;
            }
            let position = ((drag.x - knob / 2.0) / (drag.w - knob).max(1.0)).clamp(0.0, 1.0);
            set(ui, position, drag.phase == rune::Phase::Up);
        })
        .child(
            row()
                .key("rail")
                .w(width)
                .h(4.0)
                .radius(2.0)
                .fill(c.layer_03)
                .child(
                    el().key("fill")
                        .w((width - knob) * value + knob / 2.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(c.icon_accent),
                )
                .a11y_hidden(),
        )
        .child(
            el().key("knob")
                .absolute((width - knob) * value, 4.0)
                .size(knob, knob)
                .radius(knob / 2.0)
                .fill(c.knob)
                .border(p.hair.max(0.5), c.border_strong)
                .a11y_hidden(),
        )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rune::text::TextSystem;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime};

    use super::*;
    use crate::app_settings::AppSettings;
    use crate::rune_ui::{Service, offscreen};

    thread_local! {
        static SELECTED: Cell<usize> = const { Cell::new(0) };
        static HITS: Cell<usize> = const { Cell::new(0) };
    }

    fn test_view(_: &Ui, _: &mut Cx<Ui>) -> El {
        let current = SELECTED.with(Cell::get);
        let mut list = col()
            .key("list")
            .role("list")
            .focus_group()
            .size(240.0, 120.0);
        for i in 0..2 {
            let item = el()
                .key(format!("row-{i}"))
                .role("listitem")
                .size(200.0, 40.0);
            list = list.child(source_item(
                select_at_once(item, current == i, move |_| {
                    SELECTED.with(|cell| cell.set(i));
                    HITS.with(|cell| cell.set(cell.get() + 1));
                }),
                current == i,
            ));
        }
        list
    }

    fn row_runtime() -> Runtime<Ui> {
        SELECTED.with(|cell| cell.set(0));
        HITS.with(|cell| cell.set(0));
        let state = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt =
            offscreen::runtime(state, test_view, (240.0, 120.0), Env::new(true, 1.0), text);
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    #[test]
    fn select_at_once_fires_once_on_same_frame_press_and_release() {
        let mut rt = row_runtime();
        let (x, y) = rt.find("row-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.settle_all();
        rt.frame(0.0);

        assert_eq!(SELECTED.with(Cell::get), 1);
        assert_eq!(HITS.with(Cell::get), 1);
    }

    #[test]
    fn select_at_once_keeps_keyboard_space_and_enter_activation() {
        let mut rt = row_runtime();

        rt.update(|_, tx| tx.focus("row-1", true));
        rt.settle_all();
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(SELECTED.with(Cell::get), 1);
        assert_eq!(HITS.with(Cell::get), 1);

        rt.update(|_, tx| tx.focus("row-0", true));
        rt.settle_all();
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(SELECTED.with(Cell::get), 0);
        assert_eq!(HITS.with(Cell::get), 2);
    }
}
