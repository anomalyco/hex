//! The setup panel is independent of the display overlay so it can also
//! be mounted in a dedicated capture-excluded window.

use rune::{Align, Anim, Cursor, Curve, Easing, El, Icon, Side, Tx, el, icon, row, text};

use super::contract::{HudAction, HudDisplay, HudInputChannel, HudSnapshot};
use super::icons;
use super::menus::Menu;
use super::placement;
use super::setup::metrics::*;
use super::setup::{Anchor, SetupHost, SetupMenu, editable};
use super::tooltip::Tooltip;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::controls::Paint;

/// Display-local bounds for both the panel and `Menu::view`, anchored to
/// the committed target rectangle (`None` for full screen or empty).
pub(crate) fn placement(
    display: HudDisplay,
    target: Option<[f32; 4]>,
    top_tag: Option<[f32; 4]>,
    camera: Option<[f32; 4]>,
) -> [f32; 4] {
    placement::anchor(
        display,
        [WIDTH, HEIGHT],
        target,
        top_tag,
        camera,
        placement::Preference::Setup,
    )
}

// Rune's Color::mix interpolates in linear light. The approved gradient
// and active edge use color-mix(in srgb), most noticeable in light mode.
fn ink_mix(p: Paint, fraction: f32) -> rune::Color {
    use rune_motion::{srgb_decode, srgb_encode};
    let base = p.k.c.bg_base;
    let ink = p.text();
    let mix = |a, b| srgb_decode(srgb_encode(a) * (1.0 - fraction) + srgb_encode(b) * fraction);
    rune::Color {
        r: mix(base.r, ink.r),
        g: mix(base.g, ink.g),
        b: mix(base.b, ink.b),
        ..base
    }
}

pub(crate) fn view<S: SetupHost>(p: Paint, host: &S, [x, y]: [f32; 2], reduced: bool) -> El {
    if host.snapshot().phase != super::contract::HudPhase::Setup
        || host.snapshot().selection.is_empty_area()
    {
        return el();
    }
    let mut root = el()
        .absolute(x, y)
        .size(WIDTH, HEIGHT)
        .child(panel(p, host, reduced));
    if let Some(status) = &host.snapshot().status {
        let message = tr(status.message_key);
        root = root.child(
            row()
                .key("hud-setup-status")
                .anchored_fit("hud-setup", Side::Top, Align::Center, 8.0)
                .anchored_margin(4.0)
                .role("status")
                .label(message)
                .max_w(WIDTH)
                .px(12.0)
                .py(8.0)
                .radius(p.k.radius.lg)
                .fill(p.k.c.bg_base)
                .border(p.hair, p.k.c.border_weak)
                .child(
                    text(message)
                        .font(p.description())
                        .color(p.k.c.danger.fg)
                        .a11y_hidden(),
                ),
        );
    } else if host.active_menu().is_none()
        && !host.setup().dragging()
        && let Some(tip) = host.setup().tooltip.bound_view(p)
    {
        root = root.child(tip);
    }
    root
}

fn tooltip<S: SetupHost>(button: El, anchor: Anchor) -> El {
    Tooltip::bind(button, anchor.key, anchor.label, |host: &mut S| {
        if host.active_menu().is_some() || host.setup().dragging() {
            return None;
        }
        Some(&mut host.setup_mut().tooltip)
    })
}

fn panel<S: SetupHost>(p: Paint, host: &S, reduced: bool) -> El {
    let c = &p.k.c;
    let mut panel = el()
        .key("hud-setup")
        .size(WIDTH, HEIGHT)
        .role("group")
        .label(tr("Record screen"))
        .hit()
        .on_background_press(|_: &mut S, tx: &mut Tx| tx.blur())
        .radius(RADIUS)
        .fill(c.bg_base)
        .border(p.hair, c.border_weak)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    for shadow in &p.k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    let mut content = el().size(WIDTH, HEIGHT).clip_rounded(RADIUS);
    for (i, kind) in RecordKind::ALL.into_iter().enumerate() {
        content = content.child(source(p, host, i, kind));
    }
    let tiles = tiles(host.snapshot());
    let mut grid = el()
        .absolute(0.0, TILE_Y - RULE)
        .size(WIDTH, 2.0 * (TILE_H + RULE))
        .fill(c.border_weak);
    for (index, tile) in tiles.iter().enumerate() {
        let rect = tile_rect(index, tiles.len());
        grid = grid.child(tile.view(p, host, rect, reduced));
        if let Some(menu @ (SetupMenu::Microphone | SetupMenu::Camera)) = tile.menu {
            grid = grid.child(arrow(p, host, rect, tile.on, menu));
        }
    }
    panel.child(content.child(grid).child(record(p, host, reduced)))
}

fn button(p: Paint, anchor: &Anchor, origin_y: f32) -> El {
    let [x, y, w, h] = anchor.rect;
    el().key(anchor.key)
        .absolute(x, y - origin_y)
        .size(w, h)
        .center()
        .hit()
        .focusable(true)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(anchor.label.clone())
        .focus_ring(1.0, -3.0, p.k.c.border_focus)
}

fn source_info<S: SetupHost>(
    host: &S,
    kind: RecordKind,
) -> (&'static str, &'static str, &'static Icon) {
    match kind {
        RecordKind::Area => {
            let label = if host.setup().crop {
                tr("Restore previous area")
            } else if host.snapshot().target == kind {
                tr("Select a new area")
            } else {
                tr("Area")
            };
            ("hud-area", label, &icons::AREA)
        }
        RecordKind::Window => ("hud-window", tr("Window"), &icons::WINDOW),
        RecordKind::Screen => ("hud-screen", tr("Full screen"), &icons::FULL_SCREEN),
    }
}

fn source<S: SetupHost>(p: Paint, host: &S, index: usize, kind: RecordKind) -> El {
    let hud = host.snapshot();
    let active = hud.target == kind;
    let (key, label, glyph) = source_info(host, kind);
    let anchor = Anchor {
        key,
        label: label.to_owned(),
        rect: [
            SOURCE_INSET + index as f32 * (SOURCE_W + SOURCE_GAP),
            SOURCE_INSET,
            SOURCE_W,
            SOURCE_H,
        ],
    };
    let mut control = button(p, &anchor, 0.0)
        .checked(active)
        .disabled(!editable(hud))
        .radius(RADIUS - SOURCE_INSET)
        .hover_fill(p.k.c.layer_01)
        .child(icon(glyph, ICON).color(p.text()).a11y_hidden())
        .on_press(move |host: &mut S, tx: &mut Tx| {
            let previous = host.snapshot().target;
            if let Some(action) = host.setup_mut().target(previous, kind) {
                host.dispatch(action, tx);
            }
        });
    if active {
        control = control.fill(p.k.c.pressed);
    }
    tooltip::<S>(control, anchor)
}

pub(super) fn tile_rect(index: usize, count: usize) -> [f32; 4] {
    let columns = if count == 4 { 2 } else { 3 };
    let pitch = (WIDTH + RULE) / columns as f32;
    let span = if count == 5 && index == 4 { 2.0 } else { 1.0 };
    [
        (index % columns) as f32 * pitch,
        TILE_Y + (index / columns) as f32 * (TILE_H + RULE),
        span * pitch - RULE,
        TILE_H,
    ]
}

pub(super) struct Tile {
    pub(super) key: &'static str,
    label: String,
    glyph: &'static Icon,
    pub(super) on: bool,
    pub(super) action: Option<HudAction>,
    menu: Option<SetupMenu>,
}

pub(super) fn tiles(hud: &HudSnapshot) -> Vec<Tile> {
    let d = &hud.devices;
    let mic = match d.microphone.as_str() {
        RECORD_MICROPHONE_DEFAULT | RECORD_MICROPHONE_NONE => tr("Microphone").to_owned(),
        name => tr_fill("Microphone: {}", name),
    };
    let mut tiles = vec![
        Tile {
            key: "hud-mic",
            label: mic,
            glyph: &icons::MIC,
            on: d.microphone_on && d.microphone != RECORD_MICROPHONE_NONE,
            action: Some(HudAction::Tile(HudInputChannel::Microphone)),
            menu: Some(SetupMenu::Microphone),
        },
        Tile {
            key: "hud-audio",
            label: tr("System audio").to_owned(),
            glyph: &icons::SYSTEM_AUDIO,
            on: d.system_audio && d.system_audio_available,
            action: Some(HudAction::Tile(HudInputChannel::SystemAudio)),
            menu: None,
        },
        if d.camera_available {
            let label = if !d.camera_on {
                tr("Camera off").to_owned()
            } else if d.camera == super::contract::CAMERA_DEFAULT {
                tr_fill("Camera: {}", tr("Default camera"))
            } else {
                super::menus::cameras(d)
                    .find_map(|(id, label)| (id == d.camera).then_some(label))
                    .map_or_else(
                        || tr("Camera").to_owned(),
                        |name| tr_fill("Camera: {}", name),
                    )
            };
            Tile {
                key: "hud-camera",
                label,
                glyph: &icons::CAMERA,
                on: d.camera_on,
                action: Some(HudAction::Tile(HudInputChannel::Camera)),
                menu: Some(SetupMenu::Camera),
            }
        } else {
            Tile {
                key: "hud-camera",
                label: tr("Camera unavailable").to_owned(),
                glyph: &icons::CAMERA_UNAVAILABLE,
                on: false,
                action: None,
                menu: None,
            }
        },
    ];
    if hud.visibility.show_clicks {
        tiles.push(Tile {
            key: "hud-clicks",
            label: tr("Highlight clicks").to_owned(),
            glyph: &icons::CLICKS,
            on: hud.effects.clicks,
            action: Some(HudAction::ClickHighlights(!hud.effects.clicks)),
            menu: None,
        });
    }
    if hud.visibility.show_shortcuts {
        tiles.push(Tile {
            key: "hud-keys",
            label: tr("Show shortcuts").to_owned(),
            glyph: &icons::KEYBOARD_SHORTCUTS,
            on: hud.effects.keys,
            action: Some(HudAction::Keystrokes(!hud.effects.keys)),
            menu: None,
        });
    }
    tiles.push(Tile {
        key: "hud-options",
        label: tr("Recording options").to_owned(),
        glyph: &icons::OPTIONS,
        on: false,
        action: None,
        menu: Some(SetupMenu::Options),
    });
    tiles
}

impl Tile {
    fn view<S: SetupHost>(&self, p: Paint, host: &S, rect: [f32; 4], reduced: bool) -> El {
        let anchor = Anchor {
            key: self.key,
            rect,
            label: self.label.clone(),
        };
        let c = &p.k.c;
        if self.action.is_none() && self.menu.is_none() {
            return button(p, &anchor, TILE_Y - RULE)
                .disabled(true)
                .focusable(false)
                .cursor(Cursor::Default)
                .fill(c.bg_base)
                .child(
                    icon(self.glyph, ICON)
                        .color(c.icon_muted)
                        .opacity(0.68)
                        .a11y_hidden(),
                );
        }
        let ink = if self.on { p.text() } else { p.muted() };
        let transform = if reduced {
            Anim::INSTANT
        } else {
            Curve::tween(0.160, Easing::cubic(0.2, 0.75, 0.28, 1.0)).into()
        };
        let mut tile = button(p, &anchor, TILE_Y - RULE)
            .disabled(!editable(host.snapshot()))
            .fill(if self.on { c.layer_02 } else { c.bg_base })
            .hover_fill(c.pressed)
            .child(
                icon(self.glyph, ICON)
                    .key("glyph")
                    .a11y_hidden()
                    .color(ink)
                    .offset(0.0, if self.on { -LIFT } else { 0.0 })
                    .offset_motion(transform),
            );
        if self.on {
            tile = tile.box_shadow(rune::Shadow {
                spread: RULE,
                color: ink_mix(p, 0.18),
                ..Default::default()
            });
        }
        if let Some(action) = self.action.clone() {
            tile = tile
                .checked(self.on)
                .child(
                    el().key("dot")
                        .absolute((rect[2] - DOT) / 2.0, TILE_H - DOT_BOTTOM - DOT)
                        .size(DOT, DOT)
                        .radius(DOT / 2.0)
                        .fill(ink)
                        .opacity(if self.on { 0.6 } else { 0.0 })
                        .opacity_motion(if reduced {
                            Anim::INSTANT
                        } else {
                            Curve::tween(0.140, Easing::EASE_OUT).into()
                        })
                        .scale(if self.on { 1.0 } else { 0.45 })
                        .scale_motion(transform),
                )
                .on_press(move |host: &mut S, tx: &mut Tx| {
                    if !reduced {
                        tx.color_motion(rune::Spring::new(0.130, 0.0));
                    }
                    host.dispatch(action.clone(), tx);
                });
        } else if let Some(menu) = self.menu {
            tile = menu_button::<S>(tile, host, menu, &anchor);
        }
        tooltip::<S>(tile, anchor)
    }
}

fn menu_button<S: SetupHost>(button: El, host: &S, menu: SetupMenu, anchor: &Anchor) -> El {
    let anchor = anchor.clone();
    button
        .expanded(host.active_menu().is_some_and(|active| active.kind == menu))
        .on_press(move |host: &mut S, tx: &mut Tx| {
            host.setup_mut().tooltip.hide();
            host.setup_mut().menu_anchor_y = anchor.rect[1];
            *host.hud_menu() = Some(Menu::open(menu, anchor.key, tx));
        })
}

fn arrow<S: SetupHost>(
    p: Paint,
    host: &S,
    [x, y, w, _]: [f32; 4],
    on: bool,
    menu: SetupMenu,
) -> El {
    let (key, label) = match menu {
        SetupMenu::Microphone => ("hud-choose-mic", tr("Choose microphone")),
        SetupMenu::Camera => ("hud-choose-camera", tr("Choose camera")),
        SetupMenu::Options => unreachable!("options has no device arrow"),
    };
    let anchor = Anchor {
        key,
        label: label.to_owned(),
        rect: [x + w - ARROW - ARROW_INSET, y + ARROW_INSET, ARROW, ARROW],
    };
    let ink = if on { p.text() } else { p.muted() };
    let tint = p.k.alpha(ink, 0.12);
    let mut arrow = button(p, &anchor, TILE_Y - RULE)
        .radius(p.k.radius.lg)
        .disabled(!editable(host.snapshot()))
        .hover_fill(tint)
        .child(icon(&icons::CHEVRON_DOWN, ICON).color(ink).a11y_hidden());
    if host.active_menu().is_some_and(|active| active.kind == menu) {
        arrow = arrow.fill(tint);
    }
    tooltip::<S>(menu_button(arrow, host, menu, &anchor), anchor)
}

fn record<S: SetupHost>(p: Paint, host: &S, reduced: bool) -> El {
    let hud = host.snapshot();
    let name = match hud.target {
        RecordKind::Area => tr("Record area"),
        RecordKind::Window => tr("Record window"),
        RecordKind::Screen => tr("Record full screen"),
    };
    let c = &p.k.c;
    let enabled = host.setup().can_start(hud);
    let mut button = row()
        .key("hud-record")
        .absolute(0.0, HEIGHT - RECORD_H)
        .size(WIDTH, RECORD_H)
        .corners([0.0, 0.0, RADIUS, RADIUS])
        .center()
        .gap(8.0)
        .role("button")
        .label(name)
        .hit()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(1.0, -4.0, c.bg_base)
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.5 })
        .on_press(|host: &mut S, tx: &mut Tx| {
            if host.setup().can_start(host.snapshot()) {
                host.dispatch(HudAction::Start, tx);
            }
        });
    if !reduced {
        button = button.press_offset(0.0, 1.0);
    }
    button = if p.k.dark {
        button.fill(c.layer_02).hover_fill(c.layer_03)
    } else {
        button
            .gradient(ink_mix(p, 0.88), c.text_base)
            .hover(p.k.alpha(c.bg_base, 0.1))
    };
    button
        .child(
            el().size(RECORD_DOT, RECORD_DOT)
                .radius(RECORD_DOT / 2.0)
                .fill(c.danger.fg),
        )
        .child(
            text(name)
                .font(p.title())
                .color(if p.k.dark { c.text_base } else { c.bg_base })
                .a11y_hidden(),
        )
}
