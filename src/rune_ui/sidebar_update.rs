//! The sidebar's update: Restart to update, Download update, or a channel
//! switch, and under Restart to update what the staged dev build changed.

use super::controls::PushSize;
use super::sidebar::{FOOTER_LINE, SIDEBAR_PAD};
use super::sidebar_v2::footer_pad;
use super::*;
use crate::desktop::i18n::tr_named;
use rune::{Color, TextStyle};

const SHOWN: usize = 3;
const NOTES_TOP: f32 = 4.0;
const NOTE_GAP: f32 = 2.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MeetingHold {
    Recording,
    Finishing,
}

impl MeetingHold {
    fn reason(self) -> &'static str {
        match self {
            Self::Recording => tr("Hex is recording a meeting. You can restart once it ends."),
            Self::Finishing => {
                tr("Hex is finishing the recording. You can restart when it’s done.")
            }
        }
    }
}

/// The updater's guard decides when it's safe; the recorder mirror only
/// explains why. Neither change necessarily alters the service snapshot.
pub(super) fn poll(ui: &mut Ui) -> bool {
    ui.live() && sync_hold(ui, crate::meeting::recording())
}

fn sync_hold(ui: &mut Ui, busy: bool) -> bool {
    let hold = ui.view.as_ref().and_then(|view| {
        crate::updater::offer_hold(&view.update_status, busy)?;
        Some(if crate::meeting::active::capturing() {
            MeetingHold::Recording
        } else {
            MeetingHold::Finishing
        })
    });
    if ui.restart_hold == hold {
        return false;
    }
    ui.restart_hold = hold;
    true
}

/// An available update, as a secondary button with a dot, as wide as the
/// sidebar's items. Labs › New settings window makes it a small button only
/// as wide as its words, led by a glyph instead of the dot.
pub(super) fn control(ui: &Ui, p: Paint) -> Option<El> {
    let status = &ui.view.as_ref()?.update_status;
    let offer = crate::updater::offer(status)?;
    let hold = ui.restart_hold;
    let action = offer.action;
    let label = if hold.is_some() {
        tr("Restart after meeting").to_owned()
    } else {
        offer.label
    };
    let dot = p.accent();
    // A channel switch names the version on a second line, so a long
    // channel or version doesn't run past the button (#4234).
    let switch = match status {
        DesktopUpdateStatus::SwitchAvailable { channel, version } if hold.is_none() => {
            Some((switch_action(channel), version.clone()))
        }
        _ => None,
    };
    let extra = if switch.is_some() {
        p.meta().line_height
    } else {
        0.0
    };
    // An available update is a state, not the screen's main action.
    let button = rune_kit::Button::new(label.clone())
        .variant(rune_kit::ButtonVariant::Neutral)
        .disabled(hold.is_some())
        .on_press(move |ui: &mut Ui| ui.send(Request::Desktop(action.clone())));
    let button = if p.rows_v2 {
        let glyph = match status {
            DesktopUpdateStatus::ReadyToRestart => &sidebar_v2::UPDATE_RESTART,
            DesktopUpdateStatus::SwitchAvailable { .. } => &sidebar_v2::UPDATE_SWITCH,
            _ => &sidebar_v2::UPDATE_DOWNLOAD,
        };
        let button = button.leading_with(move |color| icon(glyph, 16.0).color(color).a11y_hidden());
        let button = match switch {
            Some((words, version)) => button
                .label_with(move |font, color| two_lines(p, font, color, words, version))
                .build_small_push(p.k)
                .h(push_height(p, rune_kit::ControlSize::Regular) + extra),
            None => button.build_small_push(p.k),
        };
        button
            .key("sidebar-update")
            .self_start()
            .pl(sidebar_v2::INSET)
            .ml(sidebar_v2::INSET)
            .my(sidebar_v2::INSET)
    } else {
        let button = button
            .label_with(move |font, color| {
                let words = match switch {
                    Some((words, version)) => two_lines(p, font, color, words, version),
                    None => text(label).key("label").font(font).color(color),
                };
                row()
                    .key("sidebar-update-control")
                    .gap(8.0)
                    .center_y()
                    .child(controls::status_dot(dot))
                    .child(words)
            })
            .build_push(p.k);
        if extra > 0.0 {
            button.h(push_height(p, rune_kit::ControlSize::Large) + extra)
        } else {
            button
        }
        .key("sidebar-update")
    };
    let Some(hold) = hold else {
        return Some(button);
    };
    let reason = hold.reason();
    Some(
        col()
            .key("sidebar-update-held")
            .gap(SIDEBAR_PAD)
            .child(button.description(reason))
            .child(
                text(reason)
                    .key("sidebar-update-reason")
                    .font(p.description())
                    .color(p.muted())
                    .wrap()
                    .px(footer_pad(p))
                    .a11y_hidden(),
            ),
    )
}

/// A push button's height at `size`, which a two-line label grows by one
/// line.
fn push_height(p: Paint, size: rune_kit::ControlSize) -> f32 {
    rune_kit::ButtonMetrics::kit(p.k).get(size).height
}

/// The switch's action, e.g. "Switch to Stable", without the version.
fn switch_action(channel: &str) -> String {
    let channel = match channel {
        "dev" => crate::app_settings::UpdateChannel::Dev.label(),
        "stable" => crate::app_settings::UpdateChannel::Stable.label(),
        other => other,
    };
    tr_named("Switch to {channel}", &[("channel", tr(channel))])
}

/// A channel switch's label: the action, then the version in small, muted
/// words below it.
fn two_lines(p: Paint, font: TextStyle, color: Color, words: String, version: String) -> El {
    col()
        .key("sidebar-update-lines")
        .items_start()
        .shrink()
        .child(
            text(words)
                .key("sidebar-update-action")
                .font(font)
                .color(color)
                .truncate(),
        )
        .child(
            text(version)
                .key("sidebar-update-version")
                .font(p.meta())
                .color(p.muted())
                .truncate(),
        )
}

/// Under Download update on Windows, why this Hex can't update itself and
/// what to do (#1352).
pub(super) fn blocked(ui: &Ui, p: Paint) -> Option<El> {
    let view = ui.view.as_ref()?;
    let why = view
        .update_blocked
        .filter(|_| view.update_status == DesktopUpdateStatus::Available)?;
    Some(
        text(tr(why))
            .key("sidebar-update-blocked")
            .font(p.k.ty.small)
            .color(p.faint())
            .wrap()
            .mt(4.0)
            .px(footer_pad(p)),
    )
}

/// What the staged dev build changed, while Restart to update shows.
pub(super) fn notes(ui: &Ui, p: Paint, cx: &Cx<Ui>) -> Option<El> {
    let view = ui.view.as_ref()?;
    let notes = view.update_notes.as_ref()?;
    if view.update_status != DesktopUpdateStatus::ReadyToRestart || notes.items.is_empty() {
        return None;
    }
    // Give navigation and the translated explanation their full height.
    // Keep the link before any preview rows, and only show whole rows.
    let mut shown = SHOWN;
    if ui.restart_hold.is_some() && !find_popover::sidebar::active(ui) {
        let last = if p.rows_v2 {
            "nav-labs-slot"
        } else {
            "nav-whats-new-slot"
        };
        let nav_end = cx.layout_with(last, |r| r[1] + r[3])?;
        let held = cx.layout_size("sidebar-update-held")?[1];
        let version = cx
            .layout_size("version-and-quit")
            .map_or(FOOTER_LINE, |r| r[1]);
        let credit = cx.layout_size("built-with-opencode").map_or(0.0, |r| r[1]);
        // Two insets around the divider and one below the footer.
        let room = cx.window_size().1
            - nav_end
            - 3.0 * SIDEBAR_PAD
            - p.hair
            - held
            - version
            - credit
            - NOTES_TOP
            - FOOTER_LINE;
        if room < 0.0 {
            return None;
        }
        shown = SHOWN.min((room / (p.meta().line_height + NOTE_GAP)) as usize);
    }
    let c = &p.k.c;
    let url = notes.url.clone();
    let link = row()
        .key("whats-new")
        .h(FOOTER_LINE)
        .px(footer_pad(p))
        .center_y()
        .self_start()
        .radius(p.k.radius.sm)
        .role("link")
        .label(tr("Release notes"))
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, -2.0, c.border_focus)
        .on_press(move |ui: &mut Ui| {
            if ui.live()
                && let Err(error) = crate::desktop::opencode_catalog::open_url(&url)
            {
                ui.error = Some(format!("{error:#}"));
            }
        })
        .child(
            text(tr("Release notes"))
                .key("label")
                .font(p.k.ty.small)
                .color(c.text_muted)
                .truncate(),
        );
    let items = notes
        .items
        .iter()
        .take(shown)
        .enumerate()
        .map(|(index, item)| {
            text(format!("· {item}"))
                .key(format!("item{index}"))
                .font(p.k.ty.small)
                .color(p.faint())
                .truncate()
                .px(footer_pad(p))
        });
    Some(
        col()
            .key("sidebar-update-notes")
            .mt(NOTES_TOP)
            .gap(NOTE_GAP)
            .child(link)
            .children(items),
    )
}

/// One of the footer's lines: small words in a hit area as tall as the
/// others, inset like the items above.
pub(super) fn styled_line(p: Paint, key: &str, words: &str, font: TextStyle, color: Color) -> El {
    row()
        .key(key)
        .h(FOOTER_LINE)
        .px(sidebar_v2::footer_pad(p))
        .center_y()
        .self_start()
        .radius(p.k.radius.sm)
        .child(text(words).key("label").font(font).color(color).truncate())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::active::mirror_event;
    use crate::meeting::watcher::ControllerEvent;
    use crate::rune_ui::accessibility_tests::{node, runtime};
    use rune::accesskit::Action;

    fn refresh(rt: &mut rune::Runtime<Ui>) {
        rt.invalidate();
        rt.settle_all();
        rt.frame(0.0);
    }

    fn press_update(rt: &mut rune::Runtime<Ui>, expected: DesktopAction) {
        assert!(rt.accessibility_action("sidebar-update", Action::Click, None));
        rt.frame(0.0);
        let Service::Fixture(sent) = &rt.state.service else {
            unreachable!()
        };
        assert!(matches!(sent.as_slice(), [Request::Desktop(action)] if *action == expected));
    }

    #[test]
    fn restart_waits_for_capture_and_finalization_then_needs_a_fresh_press() {
        for rows in [false, true] {
            let mut rt = runtime("mac-update-ready");
            rt.state.settings.labs.new_settings_window = rows;
            assert!(!sync_hold(&mut rt.state, false));
            mirror_event(&ControllerEvent::RecordingStarted {
                id: "1".into(),
                title: String::new(),
                app: String::new(),
                application: None,
                automatic: false,
            });
            for expected in [MeetingHold::Recording, MeetingHold::Finishing] {
                if expected == MeetingHold::Finishing {
                    mirror_event(&ControllerEvent::Stopping);
                }
                assert!(sync_hold(&mut rt.state, true));
                assert!(
                    !sync_hold(&mut rt.state, true),
                    "a steady hold needs no redraw"
                );
                refresh(&mut rt);
                let button = node(&rt, "sidebar-update");
                assert_eq!(button["name"], "Restart after meeting");
                assert_eq!(button["description"], expected.reason());
                let states = button["states"].as_array().unwrap();
                assert!(states.iter().any(|s| s == "disabled"));
                assert!(rt.find("sidebar-update-reason").is_some());
                assert!(rt.find("save-error").is_none());
                assert!(!rt.accessibility_action("sidebar-update", Action::Click, None));
                let (x, y) = rt.find("sidebar-update").unwrap();
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.0);
            }
            mirror_event(&ControllerEvent::Transcribing);
            assert!(!sync_hold(&mut rt.state, true));
            mirror_event(&ControllerEvent::Discarded("1".into()));
            assert!(
                !sync_hold(&mut rt.state, true),
                "recovery can outlast capture"
            );
            assert!(sync_hold(&mut rt.state, false));
            refresh(&mut rt);
            assert!(rt.find("sidebar-update-reason").is_none());
            assert_eq!(node(&rt, "sidebar-update")["name"], "Restart to update");
            assert!(matches!(&rt.state.service, Service::Fixture(sent) if sent.is_empty()));
            press_update(&mut rt, DesktopAction::RestartIntoUpdate);
        }
    }

    #[test]
    fn a_meeting_does_not_block_downloads_or_hide_errors() {
        let mut rt = runtime("mac-update-recording");
        rt.state.error = Some("Settings could not be saved".into());
        rt.state.view.as_mut().unwrap().update_status = DesktopUpdateStatus::Available;
        assert!(sync_hold(&mut rt.state, true));
        refresh(&mut rt);
        assert!(rt.find("sidebar-update-reason").is_none());
        assert!(rt.find("save-error").is_some());
        press_update(&mut rt, DesktopAction::OpenUpdate);
    }

    #[test]
    fn meeting_hold_preview_yields_to_navigation_and_returns_on_resize() {
        for scene in ["mac-update-recording", "mac-update-finishing"] {
            let mut rt = runtime(scene);
            assert_eq!(
                labs::main_panes(&rt.state).len() + 2,
                if cfg!(hex_capture) { 9 } else { 8 }
            );
            for language in crate::desktop::i18n::LANGUAGE_CHOICES
                .iter()
                .filter_map(|(code, _)| *code)
            {
                crate::desktop::i18n::apply(Some(language));
                rt.set_viewport(MIN_WINDOW_SIZE, 2.0);
                refresh(&mut rt);
                let elements = rt.elements();
                let rect = |key: &str| {
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap()
                        .rect
                };
                let nav = rect(if general::rows_v2(&rt.state) {
                    "nav-labs-slot"
                } else {
                    "nav-whats-new-slot"
                });
                let footer = rect("sidebar-update-held");
                let credit = rect("built-with-opencode");
                let reason = rect("sidebar-update-reason");
                assert!(
                    nav[1] + nav[3] <= footer[1],
                    "{scene} {language}: {nav:?} {footer:?}"
                );
                assert!(reason[1] + reason[3] <= credit[1] - FOOTER_LINE);
                assert!(
                    credit[1] + credit[3] <= MIN_WINDOW_SIZE.1 - SIDEBAR_PAD,
                    "{scene} {language}: {credit:?}"
                );
                rt.set_viewport(WINDOW_SIZE, 2.0);
                refresh(&mut rt);
                assert!(rt.find("sidebar-update-notes/item2").is_some());
            }
        }
    }

    /// Only the shared update control, at its actual sidebar width. Pin the
    /// text rasterizer so the same bundled font renders on every host.
    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
    fn meeting_hold_goldens() {
        use rune::render::Gpu;
        let Ok(gpu) = Gpu::try_new(Gpu::instance(), None) else {
            assert!(
                std::env::var_os("HEX_REQUIRE_GPU").is_none(),
                "no GPU adapter"
            );
            return;
        };
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let name = format!("rune-update-meeting-{theme}");
            let env = rune::Env {
                system_dark: dark,
                scale: 2.0,
            };
            let size = (METRICS.sidebar_w, 84.0);
            let mut rt = offscreen::runtime(
                scenes::staged_update(Some(MeetingHold::Recording)),
                |ui, cx| {
                    let p = Paint::window(cx.system_dark(), cx.env().scale);
                    col()
                        .fill(p.k.c.bg_deep)
                        .padding(SIDEBAR_PAD)
                        .children(control(ui, p))
                },
                size,
                env,
                rune::text::TextSystem::new(
                    rune_theme_opencode::FONTS,
                    rune_theme_opencode::FAMILIES,
                ),
            );
            rt.set_font_smoothing(rune::FontSmoothing::Windfoil);
            let (w, h) = ((size.0 * 2.0) as u32, (size.1 * 2.0) as u32);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            offscreen::compare_golden(&name, &folder.join(format!("{name}.png")), w, h, &pixels)
                .unwrap();
        }
    }

    fn switching(ui: &mut Ui) {
        ui.view.as_mut().unwrap().update_status = DesktopUpdateStatus::SwitchAvailable {
            channel: "stable".into(),
            version: "2.13.0-rc.12+20261220".into(),
        };
    }

    /// The switch names its channel, then its version on a line of its own,
    /// both inside the button in either sidebar (#4234).
    #[test]
    fn a_channel_switch_puts_its_version_on_a_second_line_inside_the_button() {
        for rows in [false, true] {
            let mut rt = runtime("mac-update-ready");
            rt.state.settings.labs.new_settings_window = rows;
            switching(&mut rt.state);
            refresh(&mut rt);
            assert_eq!(
                node(&rt, "sidebar-update")["name"],
                "Switch to Stable 2.13.0-rc.12+20261220"
            );
            let elements = rt.elements();
            let rect = |key: &str| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("no {key}"))
                    .rect
            };
            let button = rect("sidebar-update");
            let lines = rect("sidebar-update-lines");
            let (label, version) = (
                rect("sidebar-update-action"),
                rect("sidebar-update-version"),
            );
            assert!(
                version[1] >= label[1] + label[3],
                "rows {rows}: {label:?} {version:?}"
            );
            for inner in [lines, version] {
                assert!(inner[0] >= button[0], "rows {rows}: {inner:?} {button:?}");
                assert!(inner[0] + inner[2] <= button[0] + button[2], "rows {rows}");
                assert!(inner[1] >= button[1], "rows {rows}");
                assert!(inner[1] + inner[3] <= button[1] + button[3], "rows {rows}");
            }
            assert!(
                button[0] + button[2] <= METRICS.sidebar_w,
                "rows {rows}: {button:?}"
            );
            press_update(&mut rt, DesktopAction::ConfirmUpdateSwitch);
        }
    }

    /// The channel switch alone, in both sidebars.
    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
    fn channel_switch_goldens() {
        use rune::render::Gpu;
        let Ok(gpu) = Gpu::try_new(Gpu::instance(), None) else {
            assert!(
                std::env::var_os("HEX_REQUIRE_GPU").is_none(),
                "no GPU adapter"
            );
            return;
        };
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        for (rows, dark) in [(false, false), (false, true), (true, false), (true, true)] {
            let theme = if dark { "dark" } else { "light" };
            let layout = if rows { "-v2" } else { "" };
            let name = format!("rune-update-switch{layout}-{theme}");
            let env = rune::Env {
                system_dark: dark,
                scale: 2.0,
            };
            let size = (METRICS.sidebar_w, 64.0);
            let mut ui = scenes::staged_update(None);
            ui.settings.labs.new_settings_window = rows;
            switching(&mut ui);
            let mut rt = offscreen::runtime(
                ui,
                |ui, cx| {
                    let mut p = Paint::window(cx.system_dark(), cx.env().scale);
                    p.rows_v2 = general::rows_v2(ui);
                    col()
                        .fill(p.k.c.bg_deep)
                        .padding(SIDEBAR_PAD)
                        .children(control(ui, p))
                },
                size,
                env,
                rune::text::TextSystem::new(
                    rune_theme_opencode::FONTS,
                    rune_theme_opencode::FAMILIES,
                ),
            );
            rt.set_font_smoothing(rune::FontSmoothing::Windfoil);
            let (w, h) = ((size.0 * 2.0) as u32, (size.1 * 2.0) as u32);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            offscreen::compare_golden(&name, &folder.join(format!("{name}.png")), w, h, &pixels)
                .unwrap();
        }
    }
}
