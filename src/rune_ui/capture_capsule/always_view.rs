//! The inline `Always…` rule configurator hanging right under the `Sent to …`
//! capsule: lets the user scope the rule (subpath vs whole site, terminal
//! working folder, or non-general app) and choose whether it targets this
//! specific session or the project's newest session, then save it or jump
//! straight to Hex's `Auto-send rules` sheet.

use rune::{El, Icon, SpringPair, Transition, col, el, row, text};
use rune_theme_opencode::icons as oc;

use super::flow::AlwaysConfig;
use super::surface::{Id, LIST_Y, ellipsize, measure, medium, small};
use super::view::{BUTTON_H, ICON_BUTTON_RADIUS, press, rim};
use super::{CapsuleState, LIST_DROP, PRESENCE_BLUR, Part, tuning};
use crate::capture_host::RuleMatch;
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, Paint};
use crate::rune_ui::glass;
use crate::rune_ui::icons;

/// The least the configurator is wide. Its capsule is never narrower while
/// it is open, and it follows a wider one.
pub(crate) const POP_W: f32 = 320.0;
const POP_PAD: f32 = CAPSULE.row_inset;
const POP_RADIUS: f32 = CAPSULE.radius;
/// An option is two lines, a name over what it covers: taller than the
/// capsules' one-line 32 pt row, on the same inset and corners.
const OPTION_H: f32 = 44.0;
/// A section's header, as the Send-to list draws its own.
const HEADER_H: f32 = super::surface::HEADER_H;
/// The footer: 28 pt buttons on the popover's 6 pt inset, so Save's corners
/// turn about the popover's.
const FOOTER_H: f32 = BUTTON_H + 2.0 * POP_PAD;
/// Beside a footer button's words: All rules… starts on the options' rail.
const FOOTER_BUTTON_PX: f32 = CAPSULE.row_px;

fn scope_count(rule_match: &RuleMatch) -> usize {
    match rule_match {
        RuleMatch::Site {
            subpath: Some(_), ..
        } => 2,
        RuleMatch::Site { subpath: None, .. }
        | RuleMatch::Terminal { .. }
        | RuleMatch::App { .. } => 1,
    }
}

fn to_count(config: &AlwaysConfig) -> usize {
    if config.project_dir.is_some() { 2 } else { 1 }
}

/// Height of the inline `Always…` configurator panel in points.
pub(crate) fn always_height(config: &AlwaysConfig) -> f32 {
    let options = (scope_count(&config.rule_match) + to_count(config)) as f32;
    2.0 * POP_PAD + 2.0 * HEADER_H + options * OPTION_H + FOOTER_H
}

fn header(p: Paint, key: &str, copy: &str) -> El {
    row()
        .key(key.to_owned())
        .items_end()
        .h(HEADER_H)
        .px(CAPSULE.row_px)
        .pb(super::HEADER_PB)
        .child(text(copy).font(small()).color(p.faint()))
}

#[allow(clippy::too_many_arguments)]
fn option(
    p: Paint,
    w: f32,
    key: &str,
    id: Id,
    glyph: &'static Icon,
    name: &str,
    detail: &str,
    on: bool,
) -> El {
    let c = &p.k.c;
    let max_w = w - 2.0 * POP_PAD - 2.0 * CAPSULE.row_px - CAPSULE.icon - CAPSULE.icon_gap - 24.0;
    let name_fit = ellipsize(name, medium(), max_w.max(60.0));
    let detail_fit = ellipsize(detail, small(), max_w.max(60.0));
    let base = row().key(key.to_owned());
    let base = if on {
        base.fill(c.layer_02)
    } else {
        base.hover(c.hover)
    };
    base.h(OPTION_H)
        .px(CAPSULE.row_px)
        .gap(CAPSULE.icon_gap)
        .center_y()
        .radius(CAPSULE.inner(CAPSULE.row_inset))
        .press(c.pressed)
        .role("button")
        .label(format!("{name} · {detail}"))
        .checked(on)
        .hit()
        .on_press_tx(press(id))
        .child(rune::icon(glyph, 16.0).color(if on { p.text() } else { p.muted() }))
        .child(
            col()
                .key("copy")
                .grow(1.0)
                .shrink()
                .child(text(name_fit).font(medium()).color(p.text()))
                .child(text(detail_fit).font(small()).color(p.muted())),
        )
        .children(on.then(|| {
            rune::icon(p.k.glyph.check_small, 16.0)
                .key("check")
                .color(p.text())
        }))
}

/// Renders the inline `Always…` rule configurator right under the capsule,
/// `x` and `w` its shell's, so the two share their side walls as the
/// Send-to list and its capsule do.
pub(super) fn always_view(p: Paint, config: &AlwaysConfig, x: f32, w: f32, reduced: bool) -> El {
    let k = p.k;
    let c = &k.c;
    let mut body = col()
        .key("body")
        .absolute(0.0, 0.0)
        .w(w)
        .px(POP_PAD)
        .py(POP_PAD)
        .child(header(p, "from", tr("When I annotate")));

    match &config.rule_match {
        RuleMatch::Site {
            subpath: Some(subpath),
            host,
            ..
        } => {
            body = body
                .child(option(
                    p,
                    w,
                    "scope-narrow",
                    Id::AlwaysScopeNarrow,
                    &icons::GLOBE,
                    subpath,
                    tr("This page and pages under it"),
                    config.use_subpath,
                ))
                .child(option(
                    p,
                    w,
                    "scope-wide",
                    Id::AlwaysScopeWide,
                    &icons::GLOBE,
                    host,
                    tr("The whole site"),
                    !config.use_subpath,
                ));
        }
        RuleMatch::Site {
            subpath: None,
            host,
            ..
        } => {
            body = body.child(option(
                p,
                w,
                "scope-wide",
                Id::AlwaysScopeWide,
                &icons::GLOBE,
                host,
                tr("The whole site"),
                true,
            ));
        }
        RuleMatch::Terminal { display, .. } => {
            body = body.child(option(
                p,
                w,
                "scope-narrow",
                Id::AlwaysScopeNarrow,
                &icons::FOLDER,
                display,
                tr("Terminal folder, and folders in it"),
                true,
            ));
        }
        RuleMatch::App { name, .. } => {
            body = body.child(option(
                p,
                w,
                "scope-narrow",
                Id::AlwaysScopeNarrow,
                &oc::MONITOR,
                name,
                tr("Any window of this app"),
                true,
            ));
        }
    }

    body = body.child(header(p, "to", tr("Send to"))).child(option(
        p,
        w,
        "to-session",
        Id::AlwaysToSession,
        &oc::SPEECH_BUBBLE,
        &config.session_name,
        tr("This session, always"),
        config.to_session || config.project_dir.is_none(),
    ));
    if let Some((_, folder_name)) = &config.project_dir {
        body = body.child(option(
            p,
            w,
            "to-project",
            Id::AlwaysToProject,
            &oc::FOLDER,
            folder_name,
            tr("The project's newest session"),
            !config.to_session,
        ));
    }

    let h = always_height(config);
    let body_h = h - FOOTER_H;
    let save_label = tr("Save rule");
    let save_w = measure(save_label, medium()) + 2.0 * FOOTER_BUTTON_PX;
    let footer = row()
        .key("footer")
        .absolute(0.0, body_h)
        .size(w, FOOTER_H)
        .px(POP_PAD)
        .center_y()
        .child(
            row()
                .key("all")
                .h(BUTTON_H)
                .px(FOOTER_BUTTON_PX)
                .center_y()
                .radius(ICON_BUTTON_RADIUS)
                .hover(c.hover)
                .press(c.pressed)
                .role("button")
                .label(tr("All rules…"))
                .hit()
                .on_press_tx(press(Id::OpenRules))
                .child(text(tr("All rules…")).font(medium()).color(p.muted())),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .key("save")
                .size(save_w, BUTTON_H)
                .center()
                .radius(ICON_BUTTON_RADIUS)
                .fill(c.bg_contrast)
                .hover(c.contrast_hover)
                .press(c.contrast_pressed)
                .role("button")
                .label(save_label)
                .hit()
                .on_press_tx(press(Id::AlwaysSave))
                .child(text(save_label).font(medium()).color(c.text_contrast)),
        );
    let line = el()
        .key("footer-line")
        .absolute(0.0, body_h)
        .size(w, p.hair)
        .fill(c.border_weak);
    let blur = if reduced { 0.0 } else { PRESENCE_BLUR };
    let mut panel = el()
        .key("always-popover")
        .trace_name("always-popover")
        .absolute(x, LIST_Y)
        .size(w, h)
        .radius(POP_RADIUS);
    let glass = glass::on();
    if glass {
        panel = glass::shell(panel, glass::Lift::Card);
    } else {
        panel = panel.fill(c.bg_base);
        for shadow in &k.elevation.overlay {
            panel = panel.box_shadow(*shadow);
        }
    }
    panel = panel.child(body).child(line).child(footer);
    if k.dark && !glass {
        panel = panel.child(rim(k, w, h, POP_RADIUS));
    }
    panel
        .motion(tuning::get().island)
        .role("dialog")
        .label(tr("Auto-send rules"))
        .hit()
        .on_hover_change(|s: &mut CapsuleState, on, tx| s.hover(Part::List, on, tx))
        .on_pointer_move_local(|s: &mut CapsuleState, _, tx| s.pointer_moved(tx))
        .transition(
            Transition::offset(0.0, -LIST_DROP)
                .combined(Transition::opacity())
                .combined(Transition::blur(blur))
                .springs(SpringPair::new(
                    tuning::get().content_in,
                    tuning::get().content_out,
                )),
        )
}
