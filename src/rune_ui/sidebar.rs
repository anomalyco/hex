//! The sidebar: every pane in navigation order, their items, Quit on Linux,
//! and the footer with the version and the update check.

use rune::spacer;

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
    /// What Hex does to every dictation and in some apps, read-only: the
    /// person's agent edits it.
    Output,
    /// The old per-app editor, in the sidebar while Labs › Modes editor is on
    /// (the `--snap` scenes render it directly).
    Modes,
    /// Recorded calls and their settings, or the setup screen while off.
    Meetings,
    History,
    /// Annotate (Scrawl's captures inside Hex): past annotations (or captures
    /// when Labs › Screenshots is on) and its settings, switched in the header.
    #[cfg(hex_capture)]
    Annotate,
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
        Pane::Output,
        Pane::Modes,
        Pane::Meetings,
        Pane::History,
        #[cfg(hex_capture)]
        Pane::Annotate,
        Pane::VoiceFilter,
        Pane::HudLab,
        Pane::Activity,
    ];

    pub(super) fn shown(self, ui: &Ui) -> bool {
        let caps = ui.platform.caps;
        match self {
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
            _ => true,
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Pane::General => tr("General"),
            Pane::Output => tr("Output"),
            Pane::Modes => tr("Modes"),
            Pane::History => tr("History"),
            Pane::Meetings => tr("Meetings"),
            #[cfg(hex_capture)]
            Pane::Annotate => tr("Annotate"),
            Pane::VoiceFilter => tr("Voice Filter"),
            Pane::HudLab => "HUD Lab",
            Pane::Activity => tr("Activity"),
            Pane::WhatsNew => tr("What's new"),
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Pane::General => "nav-general",
            Pane::Output => "nav-output",
            Pane::Modes => "nav-modes",
            Pane::History => "nav-history",
            Pane::Meetings => "nav-meetings",
            #[cfg(hex_capture)]
            Pane::Annotate => "nav-annotate",
            Pane::VoiceFilter => "nav-voice-filter",
            Pane::HudLab => "nav-hud-lab",
            Pane::Activity => "nav-activity",
            Pane::WhatsNew => "nav-whats-new",
        }
    }

    pub(super) fn icon(self) -> &'static Icon {
        match self {
            Pane::General => &SETTINGS_ICON,
            Pane::Output => &OUTPUT_ICON,
            Pane::Modes => &MODES_ICON,
            Pane::History => &HISTORY_ICON,
            Pane::Meetings => &MEETINGS_ICON,
            #[cfg(hex_capture)]
            Pane::Annotate => &SCRAWL_ICON,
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

/// Sidebar rows follow OpenCode Desktop's settings navigation: 28 pt rows
/// with a 4 pt gap, so each row's highlight stays its own.
pub(super) const NAV_ROW_HEIGHT: f32 = METRICS.row_h_compact;
pub(super) const NAV_ROW_GAP: f32 = 4.0;

/// On macOS the sidebar and the pane header stand in for the title bar the
/// window draws none of: pressing their background moves the window.
pub(super) fn title_bar(element: El) -> El {
    if cfg!(target_os = "macos") {
        element.window_drag()
    } else {
        element
    }
}

/// The title bar of the content panel: the title, a view switch that stays
/// beside it, and the pane's actions on the right, between the edges the
/// cards and fields under it share. The title is the pane's level 1 heading.
pub(super) fn pane_header(p: Paint, title: &str, switch: Option<El>, actions: Vec<El>) -> El {
    title_bar(row())
        .key("pane-header")
        .h(METRICS.header_h)
        .px(METRICS.edge())
        .gap(8.0)
        .center_y()
        .child(
            text(title)
                .key("pane-title")
                .role("heading")
                .level(1)
                .font(p.title())
                .color(p.text())
                .shrink()
                .truncate(),
        )
        .children(switch.map(|switch| switch.ml(8.0)))
        .child(el().key("header-spacer").grow(1.0))
        .children(actions)
}

/// The hairline under the pane header, full bleed across the panel, so
/// every pane's body starts under the same rule and a split's divider runs
/// up to meet it.
pub(super) fn pane_header_rule(p: Paint) -> El {
    el().key("header-rule")
        .h(p.hair)
        .fill(p.k.c.border_weak)
        .a11y_hidden()
}

pub(super) fn sidebar(ui: &Ui, p: Paint) -> El {
    let mut nav = lists::source_list(col().key("nav"));
    for pane in labs::main_panes(ui) {
        nav = nav.child(nav_slot(
            p,
            pane,
            ui.pane == pane && !ui.labs_open,
            NAV_ROW_GAP / 2.0,
            NAV_ROW_GAP / 2.0,
        ));
    }
    nav = nav.child(labs::nav(ui, p));
    // Pinned to the foot of the list, but still reached by Down from Labs.
    nav = nav.child(el().key("spacer").grow(1.0)).child(nav_slot(
        p,
        Pane::WhatsNew,
        ui.pane == Pane::WhatsNew && !ui.labs_open,
        NAV_ROW_GAP / 2.0,
        NAV_ROW_GAP / 2.0,
    ));
    title_bar(col())
        .key("sidebar")
        .role("navigation")
        .w(220.0)
        .h_full()
        .pt(SIDEBAR_TOP - NAV_ROW_GAP / 2.0)
        .pb(12.0)
        .px(8.0)
        .child(nav.grow(1.0))
        .child(footer(ui, p))
}

/// Below the navigation, separated by whitespace alone: the version at the
/// left of its line with a small refresh button at the right edge, then the
/// OpenCode credit anchored at the foot. A check the person asks for says
/// how it went on a line under the version, so the version never moves;
/// what the updater is doing on its own (downloading, managed, a package
/// manager) takes the same line. An available update is the Update button
/// in place of that line.
fn footer(ui: &Ui, p: Paint) -> El {
    let c = &p.k.c;
    let line = |key: &str, words: &str, color| {
        row()
            .key(key)
            .h(FOOTER_LINE)
            .px(6.0)
            .center_y()
            .self_start()
            .radius(p.k.radius.sm)
            .child(
                text(words)
                    .key("label")
                    .font(p.k.ty.small)
                    .color(color)
                    .truncate(),
            )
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
            Some(line("update-status", tr("Hex is up to date"), c.text_muted))
        }
        Some(DesktopUpdateStatus::Failed) if ui.update_asked => Some(line(
            "update-status",
            tr("Couldn't check for updates"),
            c.text_muted,
        )),
        Some(DesktopUpdateStatus::Checking) if ui.update_asked => Some(line(
            "update-status",
            tr("Checking for updates…"),
            p.faint(),
        )),
        Some(
            DesktopUpdateStatus::Current
            | DesktopUpdateStatus::Failed
            | DesktopUpdateStatus::Checking,
        ) => None,
        Some(DesktopUpdateStatus::Managed) => Some(line(
            "update-status",
            tr("Managed by your organization"),
            p.faint(),
        )),
        Some(DesktopUpdateStatus::Downloading) => {
            Some(line("update-status", tr("Downloading update"), p.faint()))
        }
        Some(DesktopUpdateStatus::SourceBuild) if matches!(build, BuildKind::Local { .. }) => None,
        Some(DesktopUpdateStatus::SourceBuild) => Some(line(
            "update-status",
            tr("Updated from your source checkout"),
            p.faint(),
        )),
        Some(DesktopUpdateStatus::PackageManager) => Some(line(
            "update-status",
            tr("Updated by your package manager"),
            p.faint(),
        )),
        Some(DesktopUpdateStatus::PackageUpdate { command }) => Some(
            text(command.clone())
                .key("update-command")
                .font(p.k.ty.small)
                .color(p.faint())
                .wrap()
                .px(6.0)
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
        _ => version_line(ui, p, line("version", &version_label(), p.faint())),
    };
    // The refresh button pins to the right edge of the item column, so the
    // version reads flush-left and the check flush-right, both on the same
    // line as the words beside them.
    let version = match check {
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
    let about = col()
        .key("about")
        .child(version)
        .children(status)
        .children(sidebar_update::control(ui, p))
        .children(sidebar_update::notes(ui, p))
        .children(sidebar_update::blocked(ui, p));
    col()
        .key("footer")
        .mt(12.0)
        .gap(FOOTER_GROUP_GAP)
        .child(about)
        .children(built_with_opencode(p))
}

/// The manual update check: a faint refresh glyph as tall as the footer's
/// lines, named and explained for whoever can't see it. While a check runs
/// it stays put but can't be pressed.
fn check_button(p: Paint, ready: bool) -> El {
    let c = &p.k.c;
    let button = row()
        .key("update-check")
        .size(FOOTER_LINE, FOOTER_LINE)
        .center()
        .radius(p.k.radius.sm)
        .role("button")
        .label(tr("Check for updates"))
        .help(tr("Check for updates"))
        .help_above()
        .child(
            icon(&super::icons::REFRESH, CHECK_ICON)
                .key("icon")
                .color(p.faint())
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

/// Between the version/update pair and the credit: twice the air inside a
/// group, so each reads as its own without adding a divider line.
const FOOTER_GROUP_GAP: f32 = 8.0;

/// OpenCode's site: where the credit at the foot of the sidebar goes.
const OPENCODE_URL: &str = "https://opencode.ai";

/// The credit at the foot of the sidebar: faint words with OpenCode's name
/// set in medium weight at muted contrast, wherever a translation puts it.
/// The whole line is the link, and an organization that locks OpenCode
/// processing off does not show it at all.
fn built_with_opencode(p: Paint) -> Option<El> {
    if crate::policy::Policy::current().locks(crate::policy::Lock::OpenCodeProcessing) {
        return None;
    }
    let c = &p.k.c;
    let words = tr("Built with OpenCode");
    let name = words.find("OpenCode").map(|start| {
        rune::Span::new(start, start + "OpenCode".len())
            .weight(p.k.ty.small_medium.weight)
            .color(c.text_muted)
    });
    Some(
        row()
            .key("built-with-opencode")
            .h(FOOTER_LINE)
            .px(6.0)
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
                    .color(p.faint())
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
                .px(6.0)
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

/// The footer's lines: as tall as each other, so a check moves nothing.
pub(super) const FOOTER_LINE: f32 = 20.0;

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
fn nav_slot(p: Paint, pane: Pane, on: bool, above: f32, below: f32) -> El {
    col()
        .key(format!("{}-slot", pane.key()))
        // Assistive technology sees the item alone.
        .role("none")
        .pt(above)
        .pb(below)
        .hover_group()
        .on_drag(move |ui: &mut Ui, d: &mut rune::Drag, tx: &mut Tx| {
            select_on_down(ui, d, tx, pane)
        })
        .on_press_tx(move |ui: &mut Ui, tx: &mut Tx| ui.select_pane(pane, tx))
        .child(nav_item(p, pane, on))
}

/// Switch on pointer down, like a native sidebar; the press keeps keyboard
/// activation.
fn select_on_down(ui: &mut Ui, d: &mut rune::Drag, tx: &mut Tx, pane: Pane) {
    if d.phase == rune::Phase::Down {
        ui.select_pane(pane, tx);
    }
}

fn nav_item(p: Paint, pane: Pane, on: bool) -> El {
    let c = &p.k.c;
    // A row of the navigation list, selected while its pane shows.
    let mut item = row()
        .key(pane.key())
        .role("listitem")
        .label(pane.title())
        .h(NAV_ROW_HEIGHT)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.sm)
        .press(c.pressed)
        .on_drag(move |ui: &mut Ui, d: &mut rune::Drag, tx: &mut Tx| {
            select_on_down(ui, d, tx, pane)
        })
        .on_press_tx(move |ui: &mut Ui, tx: &mut Tx| ui.select_pane(pane, tx))
        // The slot's hover, drawn on the item.
        .child(
            el().key("hover")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(p.k.radius.sm)
                .fill(c.hover)
                .group_opacity(0.0, 1.0)
                .a11y_hidden(),
        )
        .child(
            icon(pane.icon(), 16.0)
                .key("icon")
                .color(if on { c.icon_base } else { c.icon_muted })
                .a11y_hidden(),
        )
        .child(
            text(pane.title())
                .key("label")
                .font(p.k.ty.ui)
                .color(if on { c.text_base } else { c.text_muted })
                .truncate()
                .a11y_hidden(),
        );
    if on {
        item = item.fill(c.layer_02);
    }
    lists::source_item(item, on)
}
