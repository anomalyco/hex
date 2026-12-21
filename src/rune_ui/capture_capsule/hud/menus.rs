//! Setup-only modal menus. The host mounts the returned element after the
//! setup panel, in the same display-local coordinate space.

use rune::{El, Key, ScrollSpec, Tx, col, el, icon, row, text};

use super::contract::{
    CAMERA_DEFAULT, CAMERA_NONE, HudAction, HudDevice, HudDevices, HudOption, HudPhase, HudSnapshot,
};
use super::icons;
use super::options::{self, Page};
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{METRICS, Paint};

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;

const GAP: f32 = 8.0;
const DEVICE_W: f32 = 244.0;
const OPTIONS_W: f32 = 282.0;
const DEVICE_PAD: f32 = 6.0;
const OPTIONS_PAD: f32 = 8.0;
const DEVICE_RADIUS: f32 = 12.0;
const OPTIONS_RADIUS: f32 = 16.0;
const DEVICE_H: f32 = 32.0;
const OPTION_H: f32 = 36.0;
const HEADING_H: f32 = 28.0;
const RULE_H: f32 = 13.0;
const OPTIONS_H: f32 =
    2.0 * OPTIONS_PAD + 2.0 * HEADING_H + (Page::ALL.len() + 4) as f32 * OPTION_H + 2.0 * RULE_H;
const OPTIONS_RISE: f32 = 46.0;
const INSET: f32 = 10.0;
const CHECK_W: f32 = 14.0;
const TRACK_W: f32 = 26.0;
const TRACK_H: f32 = 16.0;
const THUMB: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKind {
    Microphone,
    Camera,
    Options,
}

impl MenuKind {
    fn title(self) -> &'static str {
        match self {
            Self::Microphone => tr("Microphone"),
            Self::Camera => tr("Camera"),
            Self::Options => tr("Recording options"),
        }
    }
}

/// The parent owns the snapshot and decides how to submit a batch. A single
/// choice sends one action; Restore defaults sends one batch.
pub(crate) trait MenuHost: 'static {
    fn hud_menu(&mut self) -> &mut Option<Menu>;
    fn hud_menu_actions(&mut self, actions: Vec<HudAction>, tx: &mut Tx);
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Menu {
    pub(crate) kind: MenuKind,
    trigger: &'static str,
    page: Option<Page>,
}

impl Menu {
    pub(crate) fn open(kind: MenuKind, trigger: &'static str, tx: &mut Tx) -> Self {
        tx.focus_when_shown(item_key(0), tx.focus_visible());
        Self {
            kind,
            trigger,
            page: None,
        }
    }

    /// `bounds` is the usable display rect, `panel` the setup shell, and
    /// `anchor_y` the top of the device arrow. All are in root-local points.
    pub(crate) fn view<S: MenuHost>(
        &self,
        p: Paint,
        s: &HudSnapshot,
        bounds: [f32; 4],
        panel: [f32; 4],
        anchor_y: f32,
    ) -> El {
        if s.phase != HudPhase::Setup {
            return el();
        }
        let title = self.kind.title();
        let (body, height, radius, pad) = match self.kind {
            MenuKind::Options => {
                let body = match self.page {
                    None => options_view::<S>(p, s),
                    Some(page) => page_view::<S>(p, s, page),
                };
                // Keep the root's placement while the shorter page hugs its content.
                (body, OPTIONS_H, OPTIONS_RADIUS, OPTIONS_PAD)
            }
            MenuKind::Microphone | MenuKind::Camera => {
                let devices = if self.kind == MenuKind::Camera {
                    camera_choices(&s.devices)
                } else {
                    microphone_choices(&s.devices)
                };
                let height = 2.0 * DEVICE_PAD + HEADING_H + DEVICE_H * devices.len() as f32;
                let mut list = col().w_full().role("radiogroup").label(title);
                let count = devices.len();
                for (index, device) in devices.into_iter().enumerate() {
                    let item =
                        control::<S>(p, index, count, &device.label, Command::Pick(device.value));
                    list = list.child(choice(p, item.h(DEVICE_H), &device.label, device.checked));
                }
                let body = col()
                    .key("hud-devices")
                    .child(heading(p, title))
                    .child(list);
                (body, height, DEVICE_RADIUS, DEVICE_PAD)
            }
        };
        let [x, y, w, max_h] = placement(self.kind, bounds, panel, anchor_y, height);
        let mut shell = col()
            .key("hud-menu")
            .absolute(x, y)
            .w(w)
            .padding(pad)
            .radius(radius)
            .fill(p.k.c.bg_base)
            .border(p.hair, p.k.c.border_weak)
            .role("dialog")
            .label(title)
            .focus_return(self.trigger)
            .modal_tx(true, dismiss::<S>)
            .hit();
        for shadow in &p.k.elevation.overlay {
            shell = shell.box_shadow(*shadow);
        }
        shell.child(
            body.w_full()
                .max_h((max_h - 2.0 * pad).max(0.0))
                .scroll(ScrollSpec::default()),
        )
    }
}

fn placement(
    kind: MenuKind,
    [bx, by, bw, bh]: [f32; 4],
    [px, py, pw, ph]: [f32; 4],
    anchor_y: f32,
    height: f32,
) -> [f32; 4] {
    let options = kind == MenuKind::Options;
    let width = if options {
        OPTIONS_W.min(0.96 * bw)
    } else {
        DEVICE_W
    }
    .min((bw - GAP).max(0.0));
    let height = height.min((bh - 2.0 * GAP).max(0.0));
    let right = px + pw + GAP;
    let left = px - width - GAP;
    let (x, overlap) = if right + width + GAP <= bx + bw {
        (right, false)
    } else if left >= bx + GAP {
        (left, false)
    } else {
        (bx + (bw - width) / 2.0, true)
    };
    let top = by + GAP;
    let bottom = by + bh - GAP;
    let above = py - GAP - height;
    let below = py + ph + GAP;
    let preferred = if overlap && above >= top {
        above
    } else if overlap && below + height <= bottom {
        below
    } else if options {
        py - OPTIONS_RISE
    } else {
        anchor_y - DEVICE_PAD
    };
    [
        x,
        preferred.clamp(top, (bottom - height).max(top)),
        width,
        height,
    ]
}

struct DeviceChoice {
    label: String,
    value: HudDevice,
    checked: bool,
}

pub(super) fn cameras(d: &HudDevices) -> impl Iterator<Item = (&str, &str)> {
    let mut seen = std::collections::HashSet::new();
    d.cameras
        .iter()
        .zip(&d.camera_labels)
        .filter_map(move |(id, label)| {
            let id = id.as_str();
            let label = label.trim();
            (!id.trim().is_empty()
                && !matches!(id, CAMERA_DEFAULT | CAMERA_NONE)
                && !label.is_empty()
                && seen.insert(id))
            .then_some((id, label))
        })
}

fn camera_choices(d: &HudDevices) -> Vec<DeviceChoice> {
    let selected = if d.camera_available && d.camera_on {
        d.camera.as_str()
    } else {
        CAMERA_NONE
    };
    let choice = |(id, label): (&str, &str)| DeviceChoice {
        label: label.to_owned(),
        value: HudDevice::Camera(id.into()),
        checked: selected == id,
    };
    let mut rows = vec![choice((CAMERA_NONE, tr("Camera off")))];
    if d.camera_available {
        rows.push(choice((CAMERA_DEFAULT, tr("Default camera"))));
        rows.extend(cameras(d).map(choice));
    }
    rows
}

fn microphone_choices(d: &HudDevices) -> Vec<DeviceChoice> {
    let selected = d.microphone.as_str();
    let enabled = d.microphone_on;
    let off = RECORD_MICROPHONE_NONE;
    let default = RECORD_MICROPHONE_DEFAULT;
    let mut rows = Vec::new();
    let mut add = |id: &str, label: &str, checked: bool| {
        rows.push(DeviceChoice {
            label: label.to_owned(),
            value: HudDevice::Microphone(id.into()),
            checked,
        });
    };
    add(off, tr("None"), !enabled || selected == off);
    add(
        default,
        tr("Same as dictation"),
        enabled && selected == default,
    );
    let mut seen = std::collections::HashSet::new();
    for name in &d.microphones {
        if name.trim().is_empty() || name == off || name == default || !seen.insert(name) {
            continue;
        }
        add(name, name, enabled && selected == name);
    }
    rows
}

#[derive(Clone)]
enum Command {
    Pick(HudDevice),
    Page(Page),
    Back(Page),
    Choose(Page, HudOption),
    Toggle(Vec<HudAction>),
    Defaults,
    Done,
}

fn dismiss<S: MenuHost>(s: &mut S, tx: &mut Tx) {
    if let Some(menu) = s.hud_menu().take() {
        tx.return_focus(menu.trigger, tx.focus_visible());
    }
}

fn activate<S: MenuHost>(s: &mut S, cmd: &Command, tx: &mut Tx) {
    let Some(menu) = s.hud_menu().as_mut() else {
        return;
    };
    match cmd {
        Command::Page(page) => {
            menu.page = Some(*page);
            focus(0, tx);
        }
        Command::Back(page) | Command::Choose(page, _) => {
            menu.page = None;
            focus(1 + *page as usize, tx);
            if let Command::Choose(_, value) = cmd {
                s.hud_menu_actions(vec![HudAction::Option(*value)], tx);
            }
        }
        Command::Pick(device) => {
            dismiss(s, tx);
            s.hud_menu_actions(vec![HudAction::Device(device.clone())], tx);
        }
        Command::Toggle(actions) => s.hud_menu_actions(actions.clone(), tx),
        Command::Defaults => s.hud_menu_actions(options::defaults(), tx),
        Command::Done => dismiss(s, tx),
    }
}

fn item_key(index: usize) -> String {
    format!("hud-menu-item-{index}")
}

fn focus(index: usize, tx: &mut Tx) {
    tx.focus(item_key(index), true);
    tx.scroll_into_view(item_key(index));
}

fn control<S: MenuHost>(p: Paint, index: usize, count: usize, name: &str, command: Command) -> El {
    let key_command = command.clone();
    row()
        .key(item_key(index))
        .h(OPTION_H)
        .px(INSET)
        .gap(GAP)
        .center_y()
        .radius(p.k.radius.lg)
        .hover(p.k.c.layer_01)
        .press(p.k.c.pressed)
        .role("button")
        .label(name)
        .focusable(true)
        .focus_ring(2.0, -2.0, p.k.c.border_focus)
        .hit()
        .on_press(move |s: &mut S, tx: &mut Tx| activate(s, &command, tx))
        .on_key(move |s: &mut S, e, tx| {
            match e.key {
                Key::Up => focus((index + count - 1) % count, tx),
                Key::Down => focus((index + 1) % count, tx),
                Key::Home => focus(0, tx),
                Key::End => focus(count - 1, tx),
                Key::Enter => activate(s, &key_command, tx),
                Key::Right if matches!(key_command, Command::Page(_)) => {
                    activate(s, &key_command, tx)
                }
                Key::Left => {
                    let Some(page) = s.hud_menu().as_ref().and_then(|menu| menu.page) else {
                        return false;
                    };
                    activate(s, &Command::Back(page), tx);
                }
                _ => return false,
            }
            true
        })
}

fn heading(p: Paint, label: &str) -> El {
    row().h(HEADING_H).px(INSET).center_y().child(
        text(label)
            .font(p.description())
            .color(p.muted())
            .truncate(),
    )
}

fn rule(p: Paint) -> El {
    row()
        .h(RULE_H)
        .px(INSET)
        .center_y()
        .child(el().w_full().h(1.0).fill(p.k.c.border_weak))
}

fn words(p: Paint, label: &str) -> El {
    text(label)
        .font(p.k.ty.ui)
        .color(p.text())
        .truncate()
        .min_w(0.0)
        .shrink()
        .a11y_hidden()
}

fn choice(p: Paint, item: El, label: &str, checked: bool) -> El {
    let mut mark = el().size(CHECK_W, CHECK_W).a11y_hidden();
    if checked {
        mark = mark.child(icon(&icons::CHECK, CHECK_W).color(p.text()));
    }
    item.w_full()
        .role("radio")
        .checked(checked)
        .child(mark)
        .child(words(p, label))
}

fn toggle(p: Paint, item: El, label: &str, on: bool) -> El {
    let inset = (TRACK_H - THUMB) / 2.0;
    let x = if on { TRACK_W - THUMB - inset } else { inset };
    let track = el()
        .size(TRACK_W, TRACK_H)
        .radius(TRACK_H / 2.0)
        .fill(if on { p.text() } else { p.k.c.pressed })
        .a11y_hidden()
        .child(
            el().absolute(x, inset)
                .size(THUMB, THUMB)
                .radius(THUMB / 2.0)
                .fill(p.k.c.bg_base),
        );
    item.w_full()
        .role("switch")
        .checked(on)
        .child(words(p, label).grow(1.0))
        .child(track)
}

fn options_view<S: MenuHost>(p: Paint, s: &HudSnapshot) -> El {
    let count = Page::ALL.len() + 5;
    let button = |i, name: &str, cmd| control::<S>(p, i, count, name, cmd);
    let retina = tr("Record at 2×");
    let one_x = s.options.scale_to_1x;
    let mut body = col()
        .key("hud-options")
        .child(heading(p, tr("Video")))
        .child(toggle(
            p,
            button(
                0,
                retina,
                Command::Toggle(vec![HudAction::Option(HudOption::OneX(!one_x))]),
            ),
            retina,
            !one_x,
        ));
    for (i, page) in Page::ALL.into_iter().enumerate() {
        let title = page.title();
        let current = page.current(s);
        let value = options::label(current);
        let mut summary = words(p, value).color(p.muted());
        if let HudOption::CameraFrame(frame) = current {
            summary = summary.key(frame.id());
        }
        let name = format!("{title}: {value}");
        body = body.child(
            button(i + 1, &name, Command::Page(page))
                .w_full()
                .child(words(p, title).grow(1.0))
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .a11y_hidden()
                        .child(summary)
                        .child(
                            icon(&rune_theme_opencode::icons::CHEVRON_RIGHT, METRICS.icon)
                                .color(p.muted()),
                        ),
                ),
        );
    }
    let clicks_label = tr("Click highlights");
    let keys_label = tr("Keyboard shortcuts");
    let show = s.visibility;
    let clicks_on = s.effects.clicks && show.show_clicks;
    let keys_on = s.effects.keys && show.show_shortcuts;
    let click_actions = if clicks_on {
        vec![HudAction::ClickHighlights(false)]
    } else if show.show_clicks {
        vec![HudAction::ClickHighlights(true)]
    } else {
        vec![
            HudAction::ShowClicks(true),
            HudAction::ClickHighlights(true),
        ]
    };
    let key_actions = if keys_on {
        vec![HudAction::Keystrokes(false)]
    } else if show.show_shortcuts {
        vec![HudAction::Keystrokes(true)]
    } else {
        vec![HudAction::ShowShortcuts(true), HudAction::Keystrokes(true)]
    };
    let restore = tr("Restore defaults");
    let done = tr("Done");
    body.child(rule(p))
        .child(heading(p, tr("Recording effects")))
        .child(toggle(
            p,
            button(count - 4, clicks_label, Command::Toggle(click_actions)),
            clicks_label,
            clicks_on,
        ))
        .child(toggle(
            p,
            button(count - 3, keys_label, Command::Toggle(key_actions)),
            keys_label,
            keys_on,
        ))
        .child(rule(p))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    button(count - 2, restore, Command::Defaults)
                        .shrink()
                        .min_w(0.0)
                        .child(words(p, restore).color(p.muted())),
                )
                .child(
                    button(count - 1, done, Command::Done)
                        .fill(p.k.c.layer_02)
                        .child(words(p, done)),
                ),
        )
}

fn page_view<S: MenuHost>(p: Paint, s: &HudSnapshot, page: Page) -> El {
    let choices = page.choices();
    let count = choices.len() + 1;
    let back = control::<S>(
        p,
        0,
        count,
        tr("Back to recording options"),
        Command::Back(page),
    )
    .child(
        icon(&icons::CHEVRON_LEFT, METRICS.icon)
            .color(p.text())
            .a11y_hidden(),
    )
    .child(words(p, page.title()));
    let mut list = col().w_full().role("radiogroup").label(page.title());
    for (i, value) in choices.into_iter().enumerate() {
        let label = options::label(value);
        let item = control::<S>(p, i + 1, count, label, Command::Choose(page, value));
        list = list.child(choice(p, item, label, value == page.current(s)));
    }
    col()
        .key("hud-option-page")
        .child(back)
        .child(rule(p))
        .child(list)
        .child(
            col().px(INSET).py(GAP).child(
                text(page.hint())
                    .font(p.description().lh(18.0))
                    .color(p.text())
                    .wrap(),
            ),
        )
}
