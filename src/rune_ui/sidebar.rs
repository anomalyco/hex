//! The sidebar: every pane in navigation order, their items, Quit on Linux,
//! and the footer with the version and the update check.

use rune::spacer;
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use super::*;

static SETTINGS_ICON: Icon = Icon {
    name: "hex-settings",
    view: 24.0,
    body: include_str!("../../assets/icons/settings.svg"),
};
static MODES_ICON: Icon = Icon {
    name: "hex-modes",
    view: 24.0,
    body: include_str!("../../assets/icons/modes.svg"),
};
static OUTPUT_ICON: Icon = Icon {
    name: "hex-output",
    view: 24.0,
    body: include_str!("../../assets/icons/output.svg"),
};
static HISTORY_ICON: Icon = Icon {
    name: "hex-history",
    view: 24.0,
    body: include_str!("../../assets/icons/history.svg"),
};
static ACTIVITY_ICON: Icon = Icon {
    name: "hex-activity",
    view: 24.0,
    body: include_str!("../../assets/icons/activity.svg"),
};
static HUD_LAB_ICON: Icon = Icon {
    name: "hex-hud-lab",
    view: 24.0,
    body: include_str!("../../assets/icons/hud-lab.svg"),
};
pub(super) static VOICE_FILTER_ICON: Icon = Icon {
    name: "hex-voice-filter",
    view: 24.0,
    body: include_str!("../../assets/icons/voice-filter.svg"),
};
static MEETINGS_ICON: Icon = Icon {
    name: "hex-meetings",
    view: 24.0,
    body: include_str!("../../assets/icons/meetings.svg"),
};
#[cfg(hex_capture)]
pub(super) static SCRAWL_ICON: Icon = Icon {
    name: "hex-scrawl",
    view: 24.0,
    body: include_str!("../../assets/icons/scrawl.svg"),
};

/// Every pane, in navigation order. Which ones show depends on the OS's
/// [`platform::Capabilities`] and opt-ins ([`Pane::shown`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Pane {
    /// Dictation, output, and application basics.
    #[default]
    General,
    /// Read-only reference for the current settings and platform.
    Shortcuts,
    /// What Hex does to every dictation and in some apps, read-only: the
    /// person's agent edits it.
    Output,
    /// The old per-app editor, in the sidebar while Labs › Modes editor is on
    /// (the `--snap` scenes render it directly).
    Modes,
    /// Recorded calls and their settings, or the setup screen while off.
    Meetings,
    History,
    /// Annotate's switch, shortcut, retention, folder, transcriber, and
    /// optional agent setup.
    #[cfg(hex_capture)]
    Annotate,
    /// Capture's screenshots, recording, shortcuts, and after-capture
    /// settings.
    #[cfg(hex_capture)]
    Capture,
    /// The Hex Microphone's driver, tuning, and try-it demo (macOS, while
    /// its Labs toggle is on).
    VoiceFilter,
    /// The dictation indicator's tuning scene (dev scene only).
    HudLab,
    /// Legacy event-log inspector scene (scene only).
    Activity,
    WhatsNew,
}

impl Pane {
    #[cfg(all(test, target_os = "linux"))]
    pub(super) const ALL: &[Pane] = &[
        Pane::General,
        Pane::Shortcuts,
        Pane::Output,
        Pane::Modes,
        Pane::Meetings,
        Pane::History,
        #[cfg(hex_capture)]
        Pane::Annotate,
        #[cfg(hex_capture)]
        Pane::Capture,
        Pane::VoiceFilter,
        Pane::HudLab,
        Pane::Activity,
    ];

    pub(super) fn shown(self, ui: &Ui) -> bool {
        let caps = ui.platform.caps;
        match self {
            Pane::Shortcuts => shortcuts::available(ui),
            Pane::HudLab | Pane::Activity => false,
            // Labs › Modes editor; scenes render the pane without the lab.
            Pane::Modes => ui.settings.labs.modes_editor,
            // An ordinary item on every OS even while off: the pane itself
            // offers to turn it on. Hidden only when an organization locks it.
            Pane::Meetings => {
                caps.meetings
                    && !crate::policy::Policy::current().locks(crate::policy::Lock::Meetings)
            }
            // On from Labs (dev builds), or while its driver is installed.
            Pane::VoiceFilter => caps.fun && fun::running(ui),
            #[cfg(hex_capture)]
            Pane::Annotate => ui.platform.scrawl.is_some(),
            #[cfg(hex_capture)]
            Pane::Capture => ui.platform.scrawl.is_some() && ui.settings.capture_lab_on(),
            _ => true,
        }
    }

    pub(super) fn header_title(self, ui: &Ui) -> &'static str {
        let _ = ui;
        self.title()
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Pane::General => tr("General"),
            Pane::Shortcuts => tr("Shortcuts"),
            Pane::Output => tr("Output"),
            Pane::Modes => tr("Modes"),
            Pane::History => tr("History"),
            Pane::Meetings => tr("Meetings"),
            #[cfg(hex_capture)]
            Pane::Annotate => tr("Annotate"),
            #[cfg(hex_capture)]
            Pane::Capture => tr("Capture"),
            Pane::VoiceFilter => tr("Voice Filter"),
            Pane::HudLab => "HUD Lab",
            Pane::Activity => tr("Activity"),
            Pane::WhatsNew => tr("What's new"),
        }
    }

    /// The title's English source, which settings search matches in every
    /// interface language.
    pub(super) fn english(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Shortcuts => "Shortcuts",
            Pane::Output => "Output",
            Pane::Modes => "Modes",
            Pane::History => "History",
            Pane::Meetings => "Meetings",
            #[cfg(hex_capture)]
            Pane::Annotate => "Annotate",
            #[cfg(hex_capture)]
            Pane::Capture => "Capture",
            Pane::VoiceFilter => "Voice Filter",
            Pane::HudLab => "HUD Lab",
            Pane::Activity => "Activity",
            Pane::WhatsNew => "What's new",
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Pane::General => "nav-general",
            Pane::Shortcuts => "nav-shortcuts",
            Pane::Output => "nav-output",
            Pane::Modes => "nav-modes",
            Pane::History => "nav-history",
            Pane::Meetings => "nav-meetings",
            #[cfg(hex_capture)]
            Pane::Annotate => "nav-annotate",
            #[cfg(hex_capture)]
            Pane::Capture => "nav-capture",
            Pane::VoiceFilter => "nav-voice-filter",
            Pane::HudLab => "nav-hud-lab",
            Pane::Activity => "nav-activity",
            Pane::WhatsNew => "nav-whats-new",
        }
    }

    pub(super) fn icon(self) -> &'static Icon {
        match self {
            Pane::General => &SETTINGS_ICON,
            Pane::Shortcuts => &icons::KEYBOARD,
            Pane::Output => &OUTPUT_ICON,
            Pane::Modes => &MODES_ICON,
            Pane::History => &HISTORY_ICON,
            Pane::Meetings => &MEETINGS_ICON,
            #[cfg(hex_capture)]
            Pane::Annotate => &SCRAWL_ICON,
            #[cfg(hex_capture)]
            Pane::Capture => &icons::CAMERA,
            Pane::VoiceFilter => &VOICE_FILTER_ICON,
            Pane::HudLab => &HUD_LAB_ICON,
            Pane::Activity => &ACTIVITY_ICON,
            Pane::WhatsNew => &icons::PLAIN_BOOK,
        }
    }
}

/// macOS draws the traffic lights over the sidebar (Rune's window has a
/// transparent, full-size title bar), so the navigation starts below them.
const SIDEBAR_TOP: f32 = if cfg!(target_os = "macos") {
    40.0
} else {
    20.0
};

/// Where the close button's top-left sits, in points from the window's
/// top-left (macOS). AppKit's own (9, 9) crowds the window's corner.
pub(super) const TRAFFIC_LIGHTS: (f32, f32) = (14.0, 14.0);

/// Where the zoom button, the last of the three, ends: in points from the
/// window's left edge (macOS). Anything at the top left starts after it.
pub(super) const TRAFFIC_LIGHTS_END: f32 =
    TRAFFIC_LIGHTS.0 + 2.0 * rune::Chrome::TRAFFIC_PITCH + rune::Chrome::TRAFFIC_LIGHT;

/// From the sidebar edge to a row, and again from the row to its contents.
pub(super) const SIDEBAR_PAD: f32 = 8.0;

/// The slot extends into half of each gap on either side.
const NAV_ROW_GAP: f32 = 2.0;

/// On macOS the sidebar and the pane header stand in for the title bar the
/// window draws none of: pressing their background moves the window.
pub(super) fn title_bar(element: El) -> El {
    if cfg!(target_os = "macos") {
        element.window_drag()
    } else {
        element
    }
}

/// The title bar of the content panel: an optional back button, the title, a
/// view switch that stays beside it, and the pane's actions on the right,
/// between the edges the cards and fields under it share. The title is the
/// pane's level 1 heading.
pub(super) fn pane_header(
    p: Paint,
    title: &str,
    back: Option<El>,
    switch: Option<El>,
    actions: Vec<El>,
    centered: bool,
) -> El {
    // Labs › New settings window: the title and its controls stay where they
    // are, and the gap under them tightens, so the first group starts closer.
    let (h, top) = if p.rows_v2 {
        (METRICS.header_h - 4.0, 2.0)
    } else {
        (METRICS.header_h, 0.0)
    };
    // Single-column settings panes share the page's content column, so the
    // title starts on the card edge at every width.
    let cap = |header: El| {
        if centered {
            header
                .w_full()
                .max_w(controls::CONTENT_W + controls::page_edge(p) * 2.0)
                .self_center()
        } else {
            header
        }
    };
    let title_el = text(title)
        .key("pane-title")
        .role("heading")
        .level(1)
        .font(tune!(
            p,
            view_font,
            view_type,
            if p.rows_v2 {
                controls::VIEW_TITLE
            } else {
                p.display().tracking(-0.3)
            }
        ))
        .color(tune!(p, view_ink, heading_color, p.text()))
        .shrink()
        .truncate();
    let heading = match back {
        Some(back) => row()
            .key("header-heading")
            .gap(4.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(back)
            .child(title_el),
        None => title_el,
    };
    let panel_w = if p.viewport.0 > 0.0 {
        p.viewport.0 - sidebar_width(p) - 8.0
    } else {
        f32::INFINITY
    };
    if panel_w < 540.0 && switch.is_some() && !actions.is_empty() {
        let header_gap: f32 = tune!(p, header_gap, 16.0);
        let leading = row()
            .key("header-leading")
            .gap(header_gap.min(12.0))
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(heading)
            .children(switch);
        let trailing = row()
            .key("header-actions")
            .gap(8.0)
            .center_y()
            .flex_wrap()
            .children(actions);
        return cap(title_bar(row())
            .key("pane-header")
            .min_h(tune!(p, header_h, h))
            .py(10.0)
            .px(controls::page_edge(p))
            .gap(8.0)
            .flex_wrap()
            .justify_between()
            .center_y()
            .child(leading)
            .child(trailing));
    }
    cap(title_bar(row())
        .key("pane-header")
        .h(tune!(p, header_h, h))
        .pt(tune!(p, header_top, top))
        .px(controls::page_edge(p))
        .gap(8.0)
        .center_y()
        .child(heading)
        .children(switch.map(|switch| switch.ml(tune!(p, header_gap, 16.0) - 8.0)))
        .child(el().key("header-spacer").grow(1.0))
        .children(actions))
}

/// A quiet back button for a pane opened from a list inside it.
pub(super) fn back_button(
    p: Paint,
    label: &str,
    on_press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    IconButton::new(&rune_theme_opencode::icons::CHEVRON_LEFT)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label(label)
        .help(label)
        .on_press(on_press)
        .build(p.k)
        .key("pane-back")
}

/// Builds the active pane's header (title, optional drill-in back button,
/// optional legacy view switch, and trailing actions).
pub(super) fn pane_header_for(ui: &Ui, p: Paint, actions: Vec<El>) -> El {
    let title = if ui.labs_open {
        tr("Labs")
    } else if ui.pane == Pane::Meetings {
        super::meetings::header_title(ui, p)
    } else {
        ui.pane.header_title(ui)
    };
    let back = (!ui.labs_open && ui.pane == Pane::Meetings)
        .then(|| super::meetings::header_back(ui, p))
        .flatten();
    let switch = if ui.labs_open {
        super::labs::view_switch(ui, p)
    } else {
        match ui.pane {
            Pane::Meetings => super::meetings::view_switch(ui, p),
            _ => None,
        }
    };
    let centered = p.rows_v2
        && (ui.labs_open
            || match ui.pane {
                Pane::General
                | Pane::Shortcuts
                | Pane::Output
                | Pane::VoiceFilter
                | Pane::WhatsNew => true,
                #[cfg(hex_capture)]
                Pane::Annotate | Pane::Capture => true,
                Pane::Meetings => {
                    if super::meetings::available(ui) {
                        ui.meetings.view == super::meetings::View::Settings
                    } else {
                        crate::policy::Policy::current().locks(crate::policy::Lock::Meetings)
                    }
                }
                _ => false,
            });
    pane_header(p, title, back, switch, actions, centered)
}

/// The hairline under the pane header, full bleed across the panel, so
/// every pane's body starts under the same rule and a split's divider runs
/// up to meet it.
pub(super) fn pane_header_rule(p: Paint) -> El {
    rule(p, "header-rule")
}

fn rule(p: Paint, key: &str) -> El {
    el().key(key)
        .h(p.hair)
        .fill(p.k.c.border_weak)
        .a11y_hidden()
}

/// The sidebar's width for the current viewport: full width at normal and
/// 1.5× sizes, trimmed slightly only when zoomed ~2× in an unresized window
/// so the main panel keeps breathing room.
pub(super) fn sidebar_width(p: Paint) -> f32 {
    let base = if p.rows_v2 {
        sidebar_v2::WIDTH
    } else {
        METRICS.sidebar_w
    };
    if p.viewport.0 > 0.0 && p.viewport.0 < 520.0 {
        base.min(176.0)
    } else {
        base
    }
}

pub(super) fn sidebar(ui: &Ui, p: Paint, cx: &Cx<Ui>) -> El {
    let labs_slot = nav_slot(
        p,
        "nav-labs",
        &labs::LABS_ICON,
        tr("Labs"),
        ui.labs_open,
        |ui, tx| {
            if !ui.labs_open {
                labs::open(ui, tx);
            }
        },
    );
    let whats_new = pane_slot(ui, p, Pane::WhatsNew);
    // Labs › New settings window: Labs goes last, as in the design, with a
    // gap above the tail.
    let mut tail: Vec<El> = vec![labs_slot, whats_new];
    if p.rows_v2 {
        tail.reverse();
        tail.insert(
            0,
            el().key("nav-tail-gap")
                .h(sidebar_v2::TAIL_GAP)
                .w_full()
                .a11y_hidden(),
        );
    }
    let nav = lists::source_list(col().key("nav"))
        .children(
            labs::main_panes(ui)
                .into_iter()
                .map(|pane| pane_slot(ui, p, pane)),
        )
        .children(tail);
    let width = sidebar_width(p);
    let edge = if p.rows_v2 {
        sidebar_v2::EDGE
    } else {
        SIDEBAR_PAD
    };
    let edge = tune!(p, sidebar_pad, edge);
    title_bar(col())
        .key("sidebar")
        .role("navigation")
        .w(tune!(p, sidebar_w, width))
        .h_full()
        .pt(SIDEBAR_TOP)
        .pb(edge)
        .px(edge)
        .child(
            find_popover::trigger(ui, p).mb(if find_popover::sidebar::active(ui) {
                find_popover::sidebar::RESULTS_GAP
            } else if p.rows_v2 {
                tune!(p, search_gap, sidebar_v2::SEARCH_GAP)
            } else {
                tune!(p, search_gap, SIDEBAR_PAD)
            }),
        )
        .child(if find_popover::sidebar::active(ui) {
            find_popover::sidebar::results(ui, p)
        } else {
            col()
                .key("nav-scroll")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .clip_soft(0.0)
                .scroll(ScrollSpec::default())
                .child(nav)
        })
        // Labs › New settings window: no rule over the footer.
        .children((!p.rows_v2).then(|| rule(p, "footer-rule").mx(-edge).my(SIDEBAR_PAD)))
        .child(footer(ui, p, cx))
}

fn pane_slot(ui: &Ui, p: Paint, pane: Pane) -> El {
    nav_slot(
        p,
        pane.key(),
        pane.icon(),
        pane.title(),
        ui.pane == pane && !ui.labs_open,
        move |ui, tx| ui.select_pane(pane, tx),
    )
}

/// Only an actual update needs space above the version and credit.
/// Keep the version and refresh button anchored while a manual check
/// runs, then show its result in the same place. Hourly checks stay quiet.
fn footer(ui: &Ui, p: Paint, cx: &Cx<Ui>) -> El {
    let c = &p.k.c;
    let v2 = p.rows_v2;
    let line = |key: &str, words: &str, color| {
        sidebar_update::styled_line(p, key, words, p.k.ty.small, color)
    };
    // Labs › New settings window: every update status reads fainter than
    // the version, in medium weight.
    let status_line = |words: &str, color| {
        if v2 {
            sidebar_update::styled_line(
                p,
                "update-status",
                words,
                p.k.ty.small_medium,
                c.text_faint,
            )
        } else {
            line("update-status", words, color)
        }
    };
    let build = ui.build_preview.unwrap_or_else(build_kind);
    let status = ui.view.as_ref().map(|view| &view.update_status);
    // The refresh button stands in for "Check for updates" while nothing
    // else is happening; a check already running can't be asked for again.
    let check = match status {
        Some(DesktopUpdateStatus::Current | DesktopUpdateStatus::Failed) => {
            Some(check_button(p, true))
        }
        Some(DesktopUpdateStatus::Checking) => Some(check_button(p, false)),
        _ => None,
    };
    let status = match status {
        None
        | Some(
            DesktopUpdateStatus::Unavailable
            | DesktopUpdateStatus::Available
            | DesktopUpdateStatus::ReadyToRestart
            | DesktopUpdateStatus::SwitchAvailable { .. },
        ) => None,
        // Only a check the person asked for says how it went (#1120); the
        // hourly check alone shows nothing.
        Some(DesktopUpdateStatus::Current) if ui.update_asked => {
            Some(status_line(tr("Hex is up to date"), c.text_muted))
        }
        Some(DesktopUpdateStatus::Failed) if ui.update_asked => {
            Some(status_line(tr("Couldn't check for updates"), c.text_muted))
        }
        Some(DesktopUpdateStatus::Checking) if ui.update_asked => {
            Some(status_line(tr("Checking for updates…"), p.muted()))
        }
        Some(
            DesktopUpdateStatus::Current
            | DesktopUpdateStatus::Failed
            | DesktopUpdateStatus::Checking,
        ) => None,
        Some(DesktopUpdateStatus::Managed) => {
            Some(status_line(tr("Managed by your organization"), p.muted()))
        }
        Some(DesktopUpdateStatus::Downloading) => {
            Some(status_line(tr("Downloading update"), p.muted()))
        }
        Some(DesktopUpdateStatus::SourceBuild) if matches!(build, BuildKind::Local { .. }) => None,
        Some(DesktopUpdateStatus::SourceBuild) => Some(status_line(
            tr("Updated from your source checkout"),
            p.muted(),
        )),
        Some(DesktopUpdateStatus::PackageManager) => Some(status_line(
            tr("Updated by your package manager"),
            p.muted(),
        )),
        Some(DesktopUpdateStatus::PackageUpdate { command }) => Some(
            text(command.clone())
                .key("update-command")
                .font(p.k.ty.small)
                .color(p.muted())
                .wrap()
                .px(sidebar_v2::footer_pad(p))
                .py(2.0),
        ),
    };
    let version = match build {
        BuildKind::Local { version, commit } => {
            let words = tr_fill("{} · Local build", &version_badge(version));
            let detail = tr("Local build · updates off");
            let version = line("version", &words, c.text_muted)
                .role("group")
                .label(words)
                .help(detail)
                .help_above();
            match commit {
                Some(sha) => version.help_row(sha),
                None => version,
            }
        }
        _ => version_line(ui, p, line("version", &version_label(), p.muted())),
    };
    // The refresh button pins to the right edge of the item column, so the
    // version reads flush-left and the check flush-right, both on the same
    // line as the words beside them. Labs › New settings window sets it right
    // after the version instead, 8 pt from its last letter.
    let version = match check {
        Some(check) if v2 => row()
            .key("version-and-check")
            .h(FOOTER_LINE)
            .center_y()
            .self_start()
            .child(version)
            .child(check.ml(CHECK_PAD - sidebar_v2::footer_pad(p))),
        Some(check) => {
            let pair = row()
                .key("version-and-check")
                .h(FOOTER_LINE)
                .center_y()
                .child(version)
                .child(spacer())
                .child(check);
            // Quit shares this line where the window draws it, so there the
            // pair takes the room Quit leaves rather than the whole column.
            if host::QUIT_IN_WINDOW {
                pair.grow(1.0)
            } else {
                pair.w_full()
            }
        }
        None => version,
    };
    let version = if host::QUIT_IN_WINDOW {
        // Long build labels and translations get a second line rather than
        // crowding the badge or overlaying Quit's hit target.
        row()
            .key("version-and-quit")
            .flex_wrap()
            .justify_between()
            .center_y()
            .child(version)
            .child(
                line("quit", tr("Quit Hex"), c.text_muted)
                    .role("button")
                    .label(tr("Quit Hex"))
                    .hover(c.hover)
                    .press(c.pressed)
                    .focusable(true)
                    .focus_ring(2.0, -2.0, c.border_focus)
                    .on_press(|ui: &mut Ui| ui.quit()),
            )
    } else {
        version
    };
    col()
        .key("footer")
        .children(status)
        .children(sidebar_update::control(ui, p))
        .children(sidebar_update::notes(ui, p, cx))
        .children(sidebar_update::blocked(ui, p))
        .child(version)
        .children(built_with_opencode(p))
}

/// The manual update check: a faint refresh glyph as tall as the footer's
/// lines, named and explained for whoever can't see it. While a check runs
/// it stays put but can't be pressed. Labs › New settings window draws it
/// narrower and at icon-faint contrast.
fn check_button(p: Paint, ready: bool) -> El {
    let c = &p.k.c;
    let (pad, ink) = if p.rows_v2 {
        (CHECK_PAD, c.icon_faint)
    } else {
        (SIDEBAR_PAD, p.muted())
    };
    let button = row()
        .key("update-check")
        .size(CHECK_ICON + 2.0 * pad, FOOTER_LINE)
        .center()
        .radius(p.k.radius.sm)
        .role("button")
        .label(tr("Check for updates"))
        .help(tr("Check for updates"))
        .help_above()
        .child(
            icon(&super::icons::REFRESH, CHECK_ICON)
                .key("icon")
                .color(ink)
                .a11y_hidden(),
        );
    if !ready {
        return button.disabled(true);
    }
    button
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, -2.0, c.border_focus)
        .on_press(|ui: &mut Ui| {
            ui.update_asked = true;
            ui.send(Request::Desktop(DesktopAction::CheckForUpdates));
        })
}

/// The refresh glyph: small enough to sit with the version's small text.
const CHECK_ICON: f32 = 12.0;

/// Labs › New settings window: room on either side of the refresh glyph.
const CHECK_PAD: f32 = 4.0;

/// OpenCode's site: where the credit at the foot of the sidebar goes.
const OPENCODE_URL: &str = "https://opencode.ai";

/// The credit at the foot of the sidebar: faint words with OpenCode's name
/// set in medium weight at muted contrast, wherever a translation puts it.
/// The whole line is the link, and an organization that locks OpenCode
/// processing off does not show it at all. Labs › New settings window sets
/// the whole line alike.
fn built_with_opencode(p: Paint) -> Option<El> {
    if crate::policy::Policy::current().locks(crate::policy::Lock::OpenCodeProcessing) {
        return None;
    }
    let c = &p.k.c;
    let words = tr("Built with OpenCode");
    let name = words.find("OpenCode").filter(|_| !p.rows_v2).map(|start| {
        rune::Span::new(start, start + "OpenCode".len())
            .weight(p.k.ty.small_medium.weight)
            .color(c.text_muted)
    });
    Some(
        row()
            .key("built-with-opencode")
            .h(FOOTER_LINE)
            .px(sidebar_v2::footer_pad(p))
            .center_y()
            .self_start()
            .radius(p.k.radius.sm)
            .role("link")
            .label(words)
            .hover(c.hover)
            .press(c.pressed)
            .focusable(true)
            .focus_ring(2.0, -2.0, c.border_focus)
            .on_press(|ui: &mut Ui| {
                if ui.live()
                    && let Err(error) = crate::desktop::opencode_catalog::open_url(OPENCODE_URL)
                {
                    ui.error = Some(format!("{error:#}"));
                }
            })
            .child(
                text(words)
                    .key("label")
                    .font(p.k.ty.small)
                    .color(p.muted())
                    .spans(Vec::from_iter(name))
                    .truncate(),
            ),
    )
}

/// The version itself links to what changed since this build.
fn release_notes_url(ui: &Ui) -> Option<String> {
    // A source or test build has no published notes for its code.
    if ui.build_preview.unwrap_or_else(build_kind) != BuildKind::Release {
        return None;
    }
    // Goldens pin the version, as the version label does.
    let version = if cfg!(test) {
        "0.0.0-dev-12"
    } else {
        crate::VERSION
    };
    crate::updater::notes::release_notes_url(version)
}

/// Published releases can link to their notes; test builds keep their badge.
fn version_line(ui: &Ui, p: Paint, version: El) -> El {
    if let Some(url) = release_notes_url(ui) {
        return version
            .key("release-notes")
            .role("link")
            .label(tr("Release notes"))
            .focusable(true)
            .focus_ring(2.0, -2.0, p.k.c.border_focus)
            .hover(p.k.c.hover)
            .press(p.k.c.pressed)
            .on_press(move |ui: &mut Ui| {
                if ui.live()
                    && let Err(error) = crate::desktop::opencode_catalog::open_url(&url)
                {
                    ui.error = Some(format!("{error:#}"));
                }
            });
    }
    if ui.build_preview.unwrap_or_else(build_kind) != BuildKind::Test {
        return version;
    }
    let c = &p.k.c;
    row()
        .key("version-row")
        .gap(2.0)
        .center_y()
        .child(version.key("version"))
        .child(
            row()
                .key("build-badge")
                .h(16.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(p.k.radius.lg)
                .border(p.hair.max(0.5), c.border_muted)
                .child(
                    controls::status_dot(c.text_faint)
                        .size(5.0, 5.0)
                        .radius(2.5),
                )
                .child(
                    text(tr("Test"))
                        .key("label")
                        .font(p.k.ty.small)
                        .color(c.text_muted),
                ),
        )
}

/// What kind of build this is, for the footer's badge. The scenes preview
/// the others on a release build.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum BuildKind {
    Release,
    Local {
        version: &'static str,
        commit: Option<&'static str>,
    },
    Test,
}

fn build_kind() -> BuildKind {
    if crate::app_paths::is_local_build() {
        BuildKind::Local {
            version: crate::VERSION,
            commit: option_env!("HEX_COMMIT"),
        }
    } else if option_env!("HEX_TEST_BUILD") == Some("1") {
        BuildKind::Test
    } else {
        BuildKind::Release
    }
}

/// Equal hit areas for the version, status links and credit.
pub(super) const FOOTER_LINE: f32 = 24.0;

/// A test build names its commit too: dev moves past a release without
/// changing the version.
fn version_label() -> String {
    // Goldens render a fixed version.
    let version = if cfg!(test) { "0.0.0" } else { crate::VERSION };
    match option_env!("HEX_COMMIT") {
        Some(commit) => version_badge(&format!("{version} (test {commit})")),
        None => version_badge(version),
    }
}

/// The version as the footer shows it: a crisp `v` badge rather than the
/// word "Version", translated so each language keeps its own convention.
fn version_badge(version: &str) -> String {
    tr_fill("v{}", version)
}

/// A sidebar item inside its slot. Slots tile the item column, each
/// reaching halfway into the gaps around its item, so wherever the pointer
/// is in the column, the nearest item shows its hover, and a press there
/// selects it.
fn nav_slot(
    p: Paint,
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    on: bool,
    press: impl Fn(&mut Ui, &mut Tx) + Copy + 'static,
) -> El {
    let c = &p.k.c;
    let v2 = p.rows_v2;
    // Labs › New settings window: taller items on the larger corner, each
    // leading with its glyph on a tile, every name alike, and the selected
    // item shaded as if pressed.
    let (h, pad, gap, radius) = if v2 {
        (
            sidebar_v2::ITEM_H,
            sidebar_v2::INSET,
            sidebar_v2::LABEL_GAP,
            sidebar_v2::RADIUS,
        )
    } else {
        (METRICS.nav_h, SIDEBAR_PAD, 8.0, p.k.radius.md)
    };
    let radius = tune!(p, nav_radius, corner, radius);
    // Labs › New settings window keeps the plain outline icon, lit in the
    // base ink when selected.
    let lead = icon(glyph, METRICS.icon)
        .key("icon")
        .color(match (v2, on) {
            (true, true) => c.text_base,
            (true, false) => c.icon_muted,
            (false, true) => c.icon_accent,
            (false, false) => c.icon_muted,
        })
        .a11y_hidden();
    let (font, ink) = match (v2, on) {
        (true, true) => (p.k.ty.ui_medium.lh(16.0), c.text_base),
        (true, false) => (p.k.ty.ui, c.text_muted),
        (false, true) => (p.item_title(true), p.text()),
        (false, false) => (p.item_title(false), p.muted()),
    };
    let mut item = row()
        .key(key)
        .role("listitem")
        .label(title)
        // The selected pane stays the first tab stop, then Search.
        .tab_index(1)
        .h(tune!(p, nav_h, h))
        .px(tune!(p, nav_pad, pad))
        .gap(tune!(p, nav_gap, gap))
        .center_y()
        .radius(radius)
        .press(c.pressed)
        .press_on_down()
        .on_press(press)
        .child(
            el().key("hover")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .fill(c.hover)
                .group_opacity(0.0, 1.0)
                .a11y_hidden(),
        )
        .child(lead)
        .child(
            text(title)
                .key("label")
                .font(font)
                .color(ink)
                .shrink()
                .truncate()
                .a11y_hidden(),
        );
    if on {
        item = item.fill(if v2 { c.pressed } else { p.selection() });
    }
    col()
        .key(format!("{key}-slot"))
        .role("none")
        .py(NAV_ROW_GAP / 2.0)
        .hover_group()
        .press_on_down()
        .on_press(press)
        .child(lists::source_item(item, on))
}
