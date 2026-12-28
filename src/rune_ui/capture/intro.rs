//! Non-blocking Capture intro screen, shown until dismissed or a first capture
//! completes, and reopenable from Capture's pane header.

use rune::{Align, Color, El, TextStyle, col, el, icon, row, text};
#[cfg(target_os = "macos")]
use rune_theme_opencode::icons::CHECK_SMALL;
use rune_theme_opencode::icons::LOCK;

use super::super::controls::{ButtonKind, METRICS, Paint, button, folder_label, status_dot};
#[cfg(target_os = "macos")]
use super::super::controls::{
    FLAT_KEYCAP_GAP, KeySize, TRAY_PADDING, flat_keycap, key_tray, keycap, quiet_button,
};
use super::super::general::keys_button;
use super::super::icons::CAMERA;
use super::super::labs::recording;
#[cfg(target_os = "macos")]
use super::super::labs::screenshots::{self, system};
#[cfg(target_os = "macos")]
use super::super::lists::allowed;
use super::super::lists::{setup_header, small_button};
#[cfg(target_os = "macos")]
use super::super::mac_fixture;
use super::super::platform::{Capabilities, Os, PlatformHost, PlatformState, ScrawlView};
#[cfg(target_os = "macos")]
use super::super::screen_recording;
#[cfg(target_os = "macos")]
use super::super::settings::shortcut_caps;
use super::super::{Pane, ShortcutTarget, Ui, portal_fixture, scroll_body};
#[cfg(target_os = "macos")]
use crate::app_settings::{HotkeyBinding, ScreenshotCorner};
use crate::desktop::i18n::{tr, tr_fill};
#[cfg(target_os = "macos")]
use crate::desktop::onboarding::PermissionKind;

#[cfg(target_os = "macos")]
const MAC_COLUMN_W: f32 = 560.0;
#[cfg(target_os = "macos")]
const NARROW_W: f32 = 680.0;
const SHORT_H: f32 = 640.0;
#[cfg(target_os = "macos")]
const PERM_SHORT_H: f32 = 720.0;
#[cfg(target_os = "macos")]
const THUMB: (f32, f32) = (136.0, 82.0);
#[cfg(target_os = "macos")]
const STACKED_ART_H: f32 = 104.0;
const BANNER_H: f32 = 156.0;
const FOLDER_MAX_CHARS: usize = 32;
const REC_BARS: [f32; 4] = [4.0, 8.0, 6.0, 4.0];

/// Renders the Capture intro for the active OS capability set.
pub(super) fn view(ui: &Ui, p: Paint) -> El {
    #[cfg(target_os = "macos")]
    if ui.platform.caps.os == Os::Macos {
        return mac_view(ui, p);
    }
    portable_view(ui, p)
}

/// Fixture scene for the macOS Capture intro in classic or rows-v2 layout.
#[cfg(target_os = "macos")]
pub(in crate::rune_ui) fn scene(ui: &mut Ui, v2: bool) {
    *ui = mac_fixture();
    init_scene(ui);
    ui.settings.labs.new_settings_window = v2;
}

/// Fixture scene for the Windows or Linux Capture intro.
pub(in crate::rune_ui) fn scene_portable(ui: &mut Ui, os: Os) {
    let caps = match os {
        Os::Windows => Capabilities::WINDOWS,
        Os::Linux | Os::Macos => Capabilities::LINUX,
    };
    *ui = portal_fixture();
    ui.platform = PlatformState::preview(caps);
    ui.host = PlatformHost::Fixture(Vec::new());
    init_scene(ui);
    ui.settings.screenshots.record_hotkey = None;
}

fn init_scene(ui: &mut Ui) {
    ui.platform.scrawl = Some(ScrawlView::preview());
    ui.settings.labs.capture = true;
    ui.settings.capture.enabled = true;
    ui.settings.screenshots.intro_seen = false;
    ui.pane = Pane::Capture;
}

#[cfg(target_os = "macos")]
fn mac_view(ui: &Ui, p: Paint) -> El {
    let narrow = p.viewport.0 > 0.0 && p.viewport.0 < NARROW_W;
    let expanded = ui.capture_folds.intro_mac_shortcuts || system::is_confirming(ui);
    let apple = system::has_backup(ui);
    let perm_key = "capture-intro-permission";
    let (perm_row, needs_perm, just_granted) =
        match screen_recording::row_with_kind(ui, p, perm_key, ButtonKind::Primary) {
            Some(perm) => (Some(perm.test_id("intro-permission")), true, false),
            None if ui.platform.asked(PermissionKind::ScreenRecording) => {
                (Some(permission_granted_row(p)), false, true)
            }
            None => (None, false, false),
        };
    let has_perm = perm_row.is_some();
    let perm_card = perm_row.map(|r| card(p, "capture-intro-permission-card", r));
    let sys_card = expanded
        .then(|| super::options(p, system::rows(ui, p)).key("capture-intro-system-shortcuts"));
    let cards = col().key("cards").w_full().gap(12.0).children(perm_card);
    let cards = cards
        .child(mac_screenshots_card(ui, p, narrow, apple))
        .child(mac_recording_card(ui, p, narrow))
        .children(sys_card);
    let header = setup_header(
        p,
        &CAMERA,
        tr("Capture your screen"),
        tr("Screenshots and recordings stay local. Your shortcuts already work."),
    );
    let extra = (!expanded).then(|| mac_shortcuts_action(p, apple));
    let foot = footer(ui, p, needs_perm, just_granted, extra);
    let column = col().key("column").w_full().max_w(MAC_COLUMN_W);
    let short_h = if has_perm { PERM_SHORT_H } else { SHORT_H };
    frame(
        p,
        column
            .gap(METRICS.section_gap)
            .child(header)
            .child(cards)
            .child(foot),
        expanded || narrow,
        short_h,
    )
}

fn portable_view(ui: &Ui, p: Paint) -> El {
    let active = recording::is_recording(ui);
    let controls = if active {
        recording_active_row(p)
    } else if !ui.records_shortcuts() {
        let msg = tr(
            "Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.",
        );
        label("no-portal", msg, p.description(), p.muted()).wrap()
    } else {
        let key_btn = keys_button(ui, p, ShortcutTarget::ScreenshotRecord).mr(0.0);
        recording_controls(ui, p, key_btn)
    };
    let desc = tr("Record your screen with your microphone. Saved clips open in History.");
    let copy = copy_column(p, tr("Screen recording"), desc, controls).w_full();
    let art = recording_schematic(p, None, BANNER_H, active);
    let body = col().key("body").w_full().padding(METRICS.row_px);
    let rec_card = card(
        p,
        "capture-intro-recording",
        body.gap(14.0).child(art).child(copy),
    );
    let header = setup_header(
        p,
        &CAMERA,
        tr("Record your screen"),
        tr("Recordings stay local and appear in History."),
    );
    let foot = footer(ui, p, false, false, None);
    let column = col().key("column").w_full().max_w(METRICS.setup_w);
    frame(
        p,
        column
            .gap(METRICS.section_gap)
            .child(header)
            .child(rec_card)
            .child(foot),
        false,
        SHORT_H,
    )
}

fn frame(p: Paint, column: El, force_scroll: bool, short_h: f32) -> El {
    let base = col().key("capture-intro").px(METRICS.gutter);
    let base = base.py(METRICS.section_gap);
    if force_scroll || (p.viewport.1 > 0.0 && p.viewport.1 < short_h) {
        let inner = base.w_full().items_center().child(column);
        scroll_body(p.k, "capture-intro-scroll", inner)
    } else {
        base.grow(1.0).shrink().center().child(column)
    }
}

fn footer(ui: &Ui, p: Paint, needs_perm: bool, just_granted: bool, extra: Option<El>) -> El {
    let kind = if needs_perm {
        ButtonKind::Secondary
    } else {
        ButtonKind::Primary
    };
    let cta = if just_granted {
        tr("Start capturing")
    } else {
        tr("Open Capture settings")
    };
    let full = folder_label(&ui.settings.screenshots.folder());
    let shown = middle_truncate(&full, FOLDER_MAX_CHARS);
    let saved = |path: &str| tr_fill("Saves to {} and History. Nothing uploads.", path);
    let lock = icon(&LOCK, 12.0).key("lock").color(p.k.c.icon_faint);
    let note = label("copy", saved(&shown), p.meta(), p.faint()).label(saved(&full));
    let note = note.align(Align::Center).wrap().shrink().min_w(0.0);
    let line = row().key("capture-intro-footer").gap(6.0).center_y();
    let line = line.justify_center().child(lock.a11y_hidden()).child(note);
    let action = button(p, "capture-intro-open-settings", cta, kind, |ui, _| {
        super::dismiss_intro(ui);
    });
    let foot = col().key("foot").w_full().items_center().gap(10.0);
    foot.child(action).children(extra).child(line)
}

fn card(p: Paint, key: &str, body: El) -> El {
    super::options(p, vec![body]).key(key)
}

fn label(key: &str, copy: impl rune::IntoTextStr, font: TextStyle, color: Color) -> El {
    text(copy).key(key).font(font).color(color)
}

fn wrap_row(key: &str, ry: f32, rx: f32) -> El {
    row().key(key).flex_wrap().gaps(ry, rx).center_y()
}

fn rect(key: impl rune::IntoMemoKey, w: f32, h: f32, r: f32, fill: Color) -> El {
    el().key(key).size(w, h).radius(r).fill(fill)
}

fn pin_all(node: El, inset: f32) -> El {
    node.pin(Some(inset), Some(inset), Some(inset), Some(inset))
}

fn copy_column(p: Paint, title: &str, description: &str, body: El) -> El {
    let head = label("title", title, p.strong(), p.text()).wrap();
    let sub = label("description", description, p.description(), p.muted()).wrap();
    col()
        .key("copy")
        .min_w(0.0)
        .gap(6.0)
        .child(head)
        .child(sub)
        .child(body)
}

fn recording_active_row(p: Paint) -> El {
    let stop = small_button(
        p,
        "capture-intro-stop-recording",
        tr("Stop recording"),
        |ui, _| {
            recording::toggle_recording(ui);
        },
    );
    row()
        .key("controls")
        .gap(8.0)
        .center_y()
        .child(status_dot(p.danger()))
        .child(stop)
}

fn recording_controls(ui: &Ui, p: Paint, control: El) -> El {
    let s = &ui.settings.screenshots;
    let conflict = (ui.platform.caps.recording_options || s.record_save_file)
        && s.record_hotkey.is_some()
        && ui.settings.active_screenshot_record_hotkey().is_none();
    let note = conflict.then(|| {
        label(
            "capture-intro-record-conflict",
            tr("Already in use"),
            p.description(),
            p.danger(),
        )
    });
    wrap_row("controls", 4.0, 8.0).child(control).children(note)
}

#[cfg(target_os = "macos")]
fn ghost(p: Paint, key: &str, text: &str, press: impl Fn(&mut Ui) + 'static) -> El {
    quiet_button(p, key, text, text, press)
}

#[cfg(target_os = "macos")]
fn mac_shortcuts_action(p: Paint, apple: bool) -> El {
    let open = |ui: &mut Ui| ui.capture_folds.intro_mac_shortcuts = true;
    let key = "capture-intro-mac-shortcuts";
    if !apple {
        return ghost(p, key, tr("Use ⇧⌘3–5 instead…"), open);
    }
    let hint = label(
        "label",
        tr("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5"),
        p.description(),
        p.muted(),
    );
    let btn = ghost(p, key, tr("Restore…"), open);
    wrap_row("capture-intro-mac-shortcuts-row", 4.0, 6.0)
        .justify_center()
        .child(hint)
        .child(btn)
}

#[cfg(target_os = "macos")]
fn permission_granted_row(p: Paint) -> El {
    let title = tr("Screen Recording is on");
    let detail = tr("You're ready to capture any window.");
    let check = icon(&CHECK_SMALL, METRICS.icon)
        .key("icon")
        .color(p.k.c.success.fg);
    let head = label("title", title, p.strong(), p.text()).wrap();
    let sub = label("description", detail, p.description(), p.muted()).wrap();
    let copy = col().key("copy").grow(1.0).shrink().min_w(0.0).gap(2.0);
    let copy = copy.a11y_hidden().child(head).child(sub);
    let badge = allowed(p, "capture-intro-permission-allowed", tr("Allowed"));
    let r = row()
        .key("capture-intro-permission")
        .role("status")
        .label(title);
    let r = r
        .description(detail)
        .w_full()
        .min_h(METRICS.row_h_described);
    r.px(METRICS.row_px)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .child(check.a11y_hidden())
        .child(copy)
        .child(badge)
}

#[cfg(target_os = "macos")]
fn mac_screenshots_card(ui: &Ui, p: Paint, narrow: bool, apple: bool) -> El {
    let s = &ui.settings.screenshots;
    let takes = crate::screenshots::system_takes_shortcut();
    let (first, second) = match (apple, takes) {
        (true, _) => (
            (Some(&s.hotkey), tr("Toolbar")),
            (s.area_hotkey.as_ref(), tr("Area")),
        ),
        (false, true) => (
            (s.area_hotkey.as_ref().or(Some(&s.hotkey)), tr("Area")),
            (s.text_hotkey.as_ref(), tr("Copy text")),
        ),
        (false, false) => (
            (Some(&s.hotkey), tr("Toolbar")),
            (s.text_hotkey.as_ref(), tr("Copy text")),
        ),
    };
    let a = binding_pair(p, "capture-intro-primary-shortcut", first.0, first.1);
    let b = binding_pair(p, "capture-intro-secondary-shortcut", second.0, second.1);
    let pairs = wrap_row("shortcuts", 6.0, 12.0).child(a).child(b);
    let desc = tr("Snap an area, window, or text. It copies right away and rests in the corner.");
    let mut copy = copy_column(p, tr("Screenshots & copy text"), desc, pairs);
    if takes {
        let warn = label(
            "label",
            tr("macOS takes this first"),
            p.description(),
            p.warning(),
        );
        let open = ghost(
            p,
            "capture-intro-keyboard-settings",
            tr("Open Keyboard Settings"),
            |_| {
                screenshots::open_keyboard_settings();
            },
        );
        copy = copy.child(
            wrap_row("capture-intro-shortcut-warning", 4.0, 8.0)
                .child(warn)
                .child(open),
        );
    }
    let (w, h) = if narrow {
        (None, STACKED_ART_H)
    } else {
        (Some(THUMB.0), THUMB.1)
    };
    let art = screenshot_schematic(p, w, h, s.stack_corner);
    mode_card(p, "capture-intro-screenshots", narrow, art, copy)
}

#[cfg(target_os = "macos")]
fn mac_recording_card(ui: &Ui, p: Paint, narrow: bool) -> El {
    let active = recording::is_recording(ui);
    let controls = if active {
        recording_active_row(p)
    } else {
        let binding = ui.settings.screenshots.record_hotkey.as_ref();
        recording_controls(
            ui,
            p,
            binding_pair(p, "capture-intro-record-shortcut", binding, tr("Record")),
        )
    };
    let desc =
        tr("Record your screen with your mic or computer audio. Saved clips open in History.");
    let copy = copy_column(p, tr("Screen recording"), desc, controls);
    let (w, h) = if narrow {
        (None, STACKED_ART_H)
    } else {
        (Some(THUMB.0), THUMB.1)
    };
    let art = recording_schematic(p, w, h, active);
    mode_card(p, "capture-intro-recording", narrow, art, copy)
}

#[cfg(target_os = "macos")]
fn mode_card(p: Paint, key: &str, narrow: bool, schematic: El, copy: El) -> El {
    let body = if narrow {
        col().gap(12.0).child(schematic).child(copy.w_full())
    } else {
        row()
            .gap(METRICS.row_px)
            .items_start()
            .child(schematic)
            .child(copy.grow(1.0).shrink())
    };
    card(p, key, body.key("body").w_full().padding(METRICS.row_px))
}

#[cfg(target_os = "macos")]
fn binding_pair(p: Paint, key: &str, binding: Option<&HotkeyBinding>, name: &str) -> El {
    let caps = binding.map(|b| shortcut_caps(b, false)).unwrap_or_default();
    let keys_key = format!("{key}-keys");
    let spoken = if caps.is_empty() {
        tr("Off").to_owned()
    } else {
        caps.join(" ")
    };
    let keys = if caps.is_empty() {
        let h = KeySize::Small.height() + TRAY_PADDING * 2.0;
        let off = label("off", tr("Off"), p.meta(), p.faint());
        let pill = row()
            .key(keys_key)
            .h(h)
            .px(8.0)
            .center()
            .radius(p.k.radius.sm);
        pill.border(p.hair.max(0.5), p.k.c.border_muted).child(off)
    } else {
        // Labs › New settings window draws compact flat keycaps, as the
        // General pane's shortcut buttons do.
        if p.rows_v2 {
            row()
                .key(keys_key)
                .gap(FLAT_KEYCAP_GAP)
                .center_y()
                .children(
                    caps.iter()
                        .enumerate()
                        .map(|(i, c)| flat_keycap(p, i, c, false)),
                )
        } else {
            let caps = caps
                .iter()
                .enumerate()
                .map(|(i, c)| keycap(p, i, c, KeySize::Small, false));
            key_tray(p, &keys_key, KeySize::Small, caps)
        }
    };
    let text_el = label("label", name, p.description(), p.muted()).a11y_hidden();
    let pair = row()
        .key(key)
        .role("group")
        .label(format!("{name}: {spoken}"));
    pair.gap(6.0)
        .center_y()
        .child(keys.a11y_hidden())
        .child(text_el)
}

#[cfg(target_os = "macos")]
fn screenshot_schematic(p: Paint, width: Option<f32>, height: f32, corner: ScreenshotCorner) -> El {
    let c = &p.k.c;
    let xs = p.k.radius.xs;
    let backdrop = schematic_window(p, false).pin(Some(12.0), Some(10.0), Some(28.0), Some(16.0));
    let inner_fill = p.k.alpha(c.white, if p.k.dark { 0.08 } else { 0.22 });
    let inner_ink = if p.k.dark { c.text_base } else { c.white };
    let inner = pin_all(el().key("inner"), 1.0)
        .fill(inner_fill)
        .border(1.0, inner_ink);
    let dim = label("label", "340 × 180", p.tabular(p.meta()), c.white);
    let readout = row().key("readout").pin(None, None, Some(4.0), Some(4.0));
    let readout = readout.px(4.0).radius(xs).fill(p.k.dark_a(0.65)).child(dim);
    let marquee = if width.is_none() {
        el().key("marquee")
            .pin(Some(48.0), Some(14.0), Some(48.0), Some(24.0))
    } else {
        el().key("marquee").absolute(42.0, 12.0).size(82.0, 44.0)
    };
    let marquee = marquee
        .radius(xs)
        .clip_rounded(xs)
        .border(1.0, p.k.dark_a(0.6));
    let marquee = marquee.child(inner).child(readout);
    let preview = el()
        .key("preview")
        .pin(Some(4.0), Some(4.0), Some(10.0), Some(6.0));
    let thumb = rect("thumb", 34.0, 20.0, xs, c.layer_02).clip_rounded(xs);
    let thumb = thumb
        .border(1.0, c.border_base)
        .child(preview.radius(1.0).fill(c.layer_04));
    let thumb = match corner {
        ScreenshotCorner::TopLeft => thumb.pin(Some(6.0), Some(6.0), None, None),
        ScreenshotCorner::TopRight => thumb.pin(None, Some(6.0), Some(6.0), None),
        ScreenshotCorner::BottomLeft => thumb.pin(Some(6.0), None, None, Some(6.0)),
        ScreenshotCorner::BottomRight => thumb.pin(None, None, Some(6.0), Some(6.0)),
    };
    schematic_shell(p, width, height, [backdrop, marquee, thumb])
}

fn recording_schematic(p: Paint, width: Option<f32>, height: f32, active: bool) -> El {
    let c = &p.k.c;
    let banner = width.is_none();
    let (ix, it, ib, pb) = if banner {
        (56.0, 16.0, 24.0, 14.0)
    } else {
        (16.0, 10.0, 18.0, 8.0)
    };
    let window = schematic_window(p, banner).pin(Some(ix), Some(it), Some(ix), Some(ib));
    let trailing = if active {
        rect("rec-stop", 5.0, 5.0, 1.0, c.text_base)
    } else {
        let bars = REC_BARS
            .into_iter()
            .enumerate()
            .map(|(i, h)| rect(format!("bar-{i}"), 2.0, h, 1.0, c.icon_faint));
        row().key("rec-bars").gap(2.0).center_y().children(bars)
    };
    let pill_h = if banner { 24.0 } else { 20.0 };
    let pill_bg = if p.k.dark { c.layer_03 } else { c.bg_base };
    let dot = rect("rec-dot", 6.0, 6.0, 3.0, c.danger.fg);
    let clock = label("rec-time", "0:12", p.tabular(p.meta()), c.text_base);
    let pill = row().key("pill").h(pill_h).px(8.0).gap(6.0).center_y();
    let pill = pill
        .radius(p.k.radius.xl)
        .fill(pill_bg)
        .border(p.hair.max(0.5), c.border_base);
    let pill = pill.child(dot).child(clock).child(trailing);
    let slot = row()
        .key("pill-slot")
        .pin(Some(0.0), None, Some(0.0), Some(pb));
    schematic_shell(
        p,
        width,
        height,
        [window, slot.justify_center().child(pill)],
    )
}

fn schematic_shell(
    p: Paint,
    width: Option<f32>,
    height: f32,
    items: impl IntoIterator<Item = El>,
) -> El {
    let r = p.k.radius.md;
    let border = pin_all(el().key("frame"), 0.0)
        .radius(r)
        .border(p.hair.max(0.5), p.k.c.border_muted);
    let shell = match width {
        Some(w) => el().size(w, height),
        None => el().w_full().h(height),
    };
    let shell = shell
        .key("schematic")
        .radius(r)
        .clip_rounded(r)
        .fill(p.k.c.bg_deep);
    shell.children(items).child(border).a11y_hidden()
}

fn schematic_window(p: Paint, banner: bool) -> El {
    let c = &p.k.c;
    let (bar_h, dot, pad, gap, lh) = if banner {
        (16.0, 3.0, 10.0, 6.0, 4.0)
    } else {
        (10.0, 2.0, 6.0, 4.0, 2.0)
    };
    let widths: &[f32] = if banner {
        &[120.0, 84.0, 96.0]
    } else {
        &[44.0, 28.0]
    };
    let dots = (0..3).map(|i| rect(format!("dot-{i}"), dot, dot, dot / 2.0, c.icon_faint));
    let lines = widths
        .iter()
        .enumerate()
        .map(|(i, &w)| rect(format!("line-{i}"), w, lh, lh / 2.0, c.layer_04));
    let bar = row().key("titlebar").w_full().h(bar_h).px(gap).gap(dot);
    let bar = bar.center_y().fill(c.layer_02).children(dots);
    let body = col()
        .key("body")
        .grow(1.0)
        .padding(pad)
        .gap(gap)
        .children(lines);
    let win = col()
        .key("window")
        .radius(p.k.radius.sm)
        .clip_rounded(p.k.radius.sm);
    win.fill(c.layer_01)
        .border(p.hair.max(0.5), c.border_muted)
        .child(bar)
        .child(body)
}

/// Shortens `value` to at most `max_chars` Unicode scalar values around `…`.
fn middle_truncate(value: &str, max_chars: usize) -> String {
    let count = value.chars().count();
    if count <= max_chars {
        return value.to_owned();
    }
    if max_chars <= 1 {
        return if max_chars == 1 {
            "…".to_owned()
        } else {
            String::new()
        };
    }
    let head = (max_chars - 1) / 2;
    let tail = (max_chars - 1) - head;
    let mut out = String::new();
    out.extend(value.chars().take(head));
    out.push('…');
    out.extend(value.chars().skip(count - tail));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::host::DesktopShortcuts;
    use crate::rune_ui::accessibility_tests::runtime;
    use crate::rune_ui::capture::{dismiss_intro, intro_shown};

    fn tap(rt: &mut rune::Runtime<Ui>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
    }

    #[test]
    fn middle_truncate_handles_short_ascii_and_unicode() {
        assert_eq!(middle_truncate("abc", 5), "abc");
        assert_eq!(middle_truncate("abcde", 5), "abcde");
        assert_eq!(middle_truncate("abcdef", 5), "ab…ef");
        assert_eq!(middle_truncate("abcdefg", 4), "a…fg");
        assert_eq!(middle_truncate("abc", 1), "…");
        assert_eq!(middle_truncate("abc", 0), "");
        assert_eq!(
            middle_truncate("日本語のフォルダ/スクリーンショット", 10),
            "日本語の…ンショット"
        );
    }

    #[test]
    fn intro_shown_dismiss_and_reopen_keeps_intro_seen() {
        let mut rt = runtime("linux-capture-intro");
        assert!(intro_shown(&rt.state));
        assert!(!rt.state.settings.screenshots.intro_seen);
        assert!(rt.find("capture-show-intro").is_none());

        tap(&mut rt, "capture-intro-open-settings");
        assert!(!intro_shown(&rt.state));
        assert!(rt.state.settings.screenshots.intro_seen);
        assert!(!rt.state.capture_folds.intro_reopened);
        assert!(rt.find("capture-show-intro").is_some());

        tap(&mut rt, "capture-show-intro");
        assert!(intro_shown(&rt.state));
        assert!(rt.state.settings.screenshots.intro_seen);
        assert!(rt.state.capture_folds.intro_reopened);
        assert!(rt.find("capture-show-intro").is_none());

        rt.update(|ui, _| {
            ui.capture_folds.intro_mac_shortcuts = true;
            dismiss_intro(ui);
        });
        assert!(!intro_shown(&rt.state));
        assert!(!rt.state.capture_folds.intro_reopened);
        assert!(!rt.state.capture_folds.intro_mac_shortcuts);
        assert!(rt.state.settings.screenshots.intro_seen);

        rt.update(|ui, _| {
            ui.settings.labs.capture = false;
            ui.settings.screenshots.intro_seen = false;
        });
        assert!(!intro_shown(&rt.state));
    }

    #[test]
    fn portable_intro_shows_single_mode_and_handles_missing_portal() {
        let mut rt = runtime("linux-capture-intro");
        assert!(rt.find("capture-intro-screenshots").is_none());
        assert!(rt.find("capture-intro-recording").is_some());
        assert!(rt.find("screenshot-record-hotkey").is_some());
        assert!(
            !rt.accessibility_json()
                .to_string()
                .contains("Test shortcut")
        );

        rt.update(|ui, _| {
            ui.view.as_mut().unwrap().listener.shortcuts = DesktopShortcuts::Commands;
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("screenshot-record-hotkey").is_none());
        assert!(rt.accessibility_json().to_string().contains(tr(
            "Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.",
        )));

        rt.update(|ui, _| {
            ui.view.as_mut().unwrap().listener.shortcuts = DesktopShortcuts::Registered;
            recording::toggle_recording(ui);
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("capture-intro-stop-recording").is_some());
        assert!(rt.find("screenshot-record-hotkey").is_none());
    }
}
