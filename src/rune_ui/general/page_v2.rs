//! Labs › New settings window: General's rows regrouped by job, in the order
//! a dictation runs: the shortcut, the microphone, transcription, spelling,
//! what happens while you talk, what Hex keeps, the app itself, then agents.
//! Rows come from the same builders as the classic page and are placed by
//! their keys, so a row a lab adds lands in its group without a second copy.
use super::*;
use crate::rune_ui::controls::section;
use crate::rune_ui::{platform_settings as os, settings_body};

/// Labs › New settings window: General groups its rows by job, with plainer
/// names and one-click controls.
pub(in crate::rune_ui) fn rows_v2(ui: &Ui) -> bool {
    crate::labs::Feature::NewSettingsWindow.on(&ui.settings)
}

/// A row's copy under Labs › New settings window, or as it is today.
pub(in crate::rune_ui) fn v2_copy(v2: bool, new: &'static str, old: &'static str) -> &'static str {
    if v2 { new } else { old }
}

/// Each group's title and the row-key prefixes it takes, in display order.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "shortcut",
        &[
            "dictation-shortcut",
            "shortcut-mode",
            "dictation-side",
            "cancel-shortcut",
            "second-dictation-shortcut",
            "model-switch",
            "extra-shortcut",
            "more-dictation-shortcut",
            "terminal-paste-shortcut",
            "annotate-shortcut",
            "configure-shortcuts",
            "paste-last",
        ],
    ),
    (
        "microphone",
        &[
            "microphone-",
            "microphone",
            "devices-error",
            "backup-microphone",
            "dictation-mic",
            "airpods",
            "avoid-bluetooth-microphone",
            "microphone-mode",
        ],
    ),
    (
        "transcription",
        &[
            "transcription-language",
            "chinese",
            "auto-languages",
            "my-languages",
            "your-languages",
            "transcription",
            "speech-engine",
            "input-source",
        ],
    ),
    (
        "spelling",
        &["vocabulary", "learn-from-corrections", "screen-vocabulary"],
    ),
    (
        "while-dictating",
        &[
            "indicator",
            "sound-set",
            "while-dictating",
            "recording-duck-volume",
            "pause-browser",
        ],
    ),
    ("history", &["history-"]),
    (
        "app",
        &[
            "launch-at-login",
            "enable-on-launch",
            "dock-icon",
            "interface-language",
            "update-channel",
            "terminal-paste",
            "clipboard-restore",
        ],
    ),
];

fn title(group: &str) -> &'static str {
    match group {
        "shortcut" => tr("Shortcut"),
        "microphone" => tr("Microphone"),
        "transcription" => tr("Transcription"),
        "spelling" => tr("Spelling"),
        "while-dictating" => tr("While dictating"),
        "history" => tr("History"),
        "app" => tr("App"),
        _ => tr("More"),
    }
}

fn row_key(row: &CardRow) -> &str {
    match row {
        CardRow::Shown(el) => el.key_ref().unwrap_or(""),
        CardRow::Folding { key, .. } => key,
    }
}

/// The group a row belongs to and its place inside it, by the longest prefix
/// that matches its key; rows no group names go to More at the end.
fn place(key: &str) -> (usize, usize) {
    let mut best: Option<(usize, usize, usize)> = None;
    for (group, (_, prefixes)) in GROUPS.iter().enumerate() {
        for (index, prefix) in prefixes.iter().enumerate() {
            if key.starts_with(prefix) && best.is_none_or(|(_, _, len)| prefix.len() > len) {
                best = Some((group, index, prefix.len()));
            }
        }
    }
    best.map_or((GROUPS.len(), 0), |(group, index, _)| (group, index))
}

/// Limited icons: only the groups of unlike rows keep theirs, where an icon
/// tells one row from the next. Shortcut, Microphone, Spelling, While
/// dictating and History are named by their heading, and their icons
/// repeat (a mic twice, a window twice) or say what the keys and switches
/// already show.
fn keeps_icon(key: &str) -> bool {
    key.starts_with("agent")
        || matches!(
            GROUPS.get(place(key).0).map(|(group, _)| *group),
            Some("transcription" | "app")
        )
}

pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let limited = ui.settings.labs.new_settings_window_icons
        == crate::app_settings::SettingsRowsIcons::Limited;
    let p = Paint {
        icon_rows: limited.then_some(keeps_icon as fn(&str) -> bool),
        ..p
    };
    let mut content = controls::page(p, "content")
        .children(os::permissions_section(ui, p))
        .children(os::error_section(ui, p));
    if ui.platform.caps.listener_control {
        content = content.child(s::listener_card(ui, p).1);
    }
    if !ui.records_shortcuts() {
        content = content.child(s::desktop_commands(ui, p));
    }
    let mut all: Vec<CardRow> = basics_rows(ui, p, layer);
    all.extend(audio(ui, p, layer));
    all.extend(dictation(ui, p, layer));
    all.extend(pasting(ui, p));
    all.extend(page::history_rows(ui, p, layer));
    all.extend(application(ui, p, layer));
    let mut groups: Vec<Vec<(usize, CardRow)>> = (0..=GROUPS.len()).map(|_| Vec::new()).collect();
    for row in all {
        let (group, index) = place(row_key(&row));
        groups[group].push((index, row));
    }
    // The agent setup sits high, after Shortcut, until it's finished, then
    // folds to the end like the other groups.
    let agents_done = crate::rune_ui::agent_card::tutorial_done(ui);
    let mut agents = Some(crate::rune_ui::agent_card::rows_v2(ui, p));
    for (index, mut rows) in groups.into_iter().enumerate() {
        if rows.is_empty() {
            continue;
        }
        rows.sort_by_key(|(index, _)| *index);
        let key = GROUPS.get(index).map_or("more", |(key, _)| key);
        let rows: Vec<CardRow> = rows.into_iter().map(|(_, row)| row).collect();
        content = content.child(section(p, key, title(key), rows));
        if !agents_done {
            content = content.children(agents.take());
        }
    }
    content = content.children(agents);
    settings_body(p, "scroll", content)
}

/// Settings search under the lab: the group a General row sits in.
pub(in crate::rune_ui) fn search_group(key: &str) -> &'static str {
    if key.starts_with("agent") {
        return tr("Agents");
    }
    let group = place(key).0;
    title(GROUPS.get(group).map_or("more", |(key, _)| key))
}

/// Settings search under the lab: a General row's key, title and line as
/// the lab shows them where they differ from today's (`None` keeps it). The agent prompts'
/// entry points at Agent setup, the group's first row.
pub(in crate::rune_ui) fn search_copy(
    ui: &Ui,
    key: &'static str,
    title: &str,
) -> Option<(&'static str, Option<&'static str>, Option<&'static str>)> {
    let mac = ui.platform.caps.os == crate::rune_ui::platform::Os::Macos;
    Some(match key {
        "shortcut-mode" => (key, Some(tr("Shortcut behavior")), None),
        "dictation-side" => (key, Some(side_name(ui)), None),
        "transcription-language" => (key, Some(tr("Dictation language")), None),
        "vocabulary" => (
            key,
            None,
            Some(tr("Names and terms Hex should spell your way")),
        ),
        "microphone-mode" => (
            key,
            Some(tr("Keep the mic ready")),
            Some(tr(
                "Dictation starts instantly. Your system shows the mic in use",
            )),
        ),
        "avoid-bluetooth-microphone" => (
            key,
            Some(if mac {
                tr("Prefer the Mac's mic over AirPods")
            } else {
                tr("Prefer another mic over Bluetooth")
            }),
            Some(tr("Bluetooth headsets sound worse while their mic is on")),
        ),
        "screen-vocabulary" => (
            key,
            Some(tr("Use names on screen")),
            Some(tr(
                "Spells names from the window you're dictating into. Never saved",
            )),
        ),
        "learn-from-corrections" => (
            key,
            Some(tr("Learn from your fixes")),
            Some(tr(
                "When you correct a pasted word, Hex adds it to Vocabulary",
            )),
        ),
        "while-dictating" => (key, Some(tr("Other audio while dictating")), None),
        "indicator" => (key, None, Some(tr("The pill that shows Hex is listening"))),
        "launch-at-login" => (key, Some(tr("Open Hex at login")), None),
        "dock-icon" => (
            key,
            Some(tr("Show in Dock")),
            Some(tr("Hex always stays in the menu bar")),
        ),
        "sound-set" if title == tr("Sounds") => (
            key,
            Some(tr("Dictation sounds")),
            Some(tr("Play when dictation starts and stops")),
        ),
        "interface-language" => (key, Some(tr("App language")), None),
        "update-channel" => (
            key,
            Some(tr("Get Dev builds")),
            Some(tr("New builds every day. They may break")),
        ),
        "history-retention-row" => (key, Some(tr("Keep history for")), None),
        "history-keep-audio" => (
            key,
            None,
            Some(tr(
                "Saves the audio so you can transcribe a dictation again",
            )),
        ),
        "history-clear-row" => (key, Some(tr("Delete all history")), None),
        _ if key.starts_with("agent-prompt") => (
            crate::rune_ui::agent_card::first_row_key(ui),
            Some(tr("Use Hex from your coding agent")),
            Some(tr("Install the hex command and skill")),
        ),
        _ => return None,
    })
}

/// The side row's name in words, for search: "Which Option key".
fn side_name(ui: &Ui) -> &'static str {
    let modifiers = s::binding(&ui.settings, ShortcutTarget::Dictation).map(|b| b.modifiers);
    match modifiers {
        Some(m) if m.control.is_some() => tr("Which Control key"),
        Some(m) if m.option.is_some() => tr("Which Option key"),
        Some(m) if m.shift.is_some() => tr("Which Shift key"),
        Some(m) if m.command.is_some() => tr("Which Command key"),
        _ => tr("Which side"),
    }
}

/// A shortcut's keys: in their tray, or under the lab with no tray round
/// them, in the other theme's keys, so a shortcut reads as keys at a glance. The
/// button they sit in shows its hover fill where the tray was, so its edge
/// appears only under the pointer.
pub(super) fn shortcut_keys(p: Paint, caps: &[String]) -> El {
    use crate::rune_ui::controls::{KEY_GAP, TRAY_PADDING};
    if !p.rows_v2 {
        let keys = caps.iter().enumerate();
        let keys = keys.map(|(index, cap)| keycap(p, index, cap, KeySize::Small, false));
        return key_tray(p, "keys", KeySize::Small, keys);
    }
    let keys_paint = crate::rune_ui::controls::key_paint(p);
    row()
        .key("keys")
        .padding(TRAY_PADDING)
        .gap(KEY_GAP)
        .center_y()
        .children(
            caps.iter()
                .enumerate()
                .map(|(index, cap)| keycap(keys_paint, index, cap, KeySize::Small, false)),
        )
}

/// A shortcut button's fill while it records. Labs › New settings window
/// shows the hover fill, so the keys sit on the same surface while you edit
/// as when you point.
pub(super) fn recording_fill(p: Paint) -> rune::Color {
    if p.rows_v2 {
        p.k.c.hover
    } else {
        p.k.c.bg_button_neutral
    }
}

/// The idle-mic setting as a switch that says what it does when on: the mic
/// stays ready.
pub(super) fn keep_mic_ready_row(ui: &Ui, p: Paint) -> CardRow {
    let description = tr("Dictation starts instantly. Your system shows the mic in use");
    icon_toggle_row(
        p,
        "microphone-mode",
        &MIC,
        tr("Keep the mic ready"),
        description,
        !ui.settings.release_microphone_while_idle,
        |ui: &mut Ui| {
            let release = !ui.settings.release_microphone_while_idle;
            ui.update(|settings| settings.release_microphone_while_idle = release);
        },
    )
    .into()
}

/// Which side of a one-modifier dictation shortcut counts, in a menu.
pub(super) fn side_row(
    ui: &Ui,
    p: Paint,
    key: &'static str,
    side: crate::app_settings::ModifierSide,
    pick: fn(&mut Ui, usize),
    layer: &mut Vec<El>,
) -> CardRow {
    use crate::rune_ui::platform_settings::SIDES;
    // Either first: it's the default and most people never change it.
    const ORDER: [usize; 3] = [1, 0, 2];
    let picked = SIDES.iter().position(|s| *s == side).unwrap_or(1);
    let selected = ORDER.iter().position(|i| *i == picked).unwrap_or(0);
    let modifiers = s::binding(&ui.settings, ShortcutTarget::Dictation).map(|b| b.modifiers);
    let mac = ui.platform.caps.os == crate::rune_ui::platform::Os::Macos;
    // The Mac names its modifiers by their glyphs, as the keys show them.
    let title = match modifiers {
        Some(m) if mac && m.control.is_some() => tr_fill("Which {} key", "⌃"),
        Some(m) if mac && m.option.is_some() => tr_fill("Which {} key", "⌥"),
        Some(m) if mac && m.shift.is_some() => tr_fill("Which {} key", "⇧"),
        Some(m) if mac && m.command.is_some() => tr_fill("Which {} key", "⌘"),
        Some(m) if m.control.is_some() => tr("Which Control key").to_owned(),
        Some(m) if m.option.is_some() => tr("Which Option key").to_owned(),
        Some(m) if m.shift.is_some() => tr("Which Shift key").to_owned(),
        Some(m) if m.command.is_some() => tr("Which Command key").to_owned(),
        _ => tr("Which side").to_owned(),
    };
    pick_row(
        ui,
        p,
        key,
        &SIDE,
        &title,
        vec![tr("Either"), tr("Left"), tr("Right")],
        selected,
        move |ui, index| pick(ui, ORDER[index]),
        layer,
    )
}

/// Where the recording indicator sits, in a menu.
pub(super) fn indicator_row(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> CardRow {
    const POSITIONS: [IndicatorPosition; 3] = [
        IndicatorPosition::Top,
        IndicatorPosition::Bottom,
        IndicatorPosition::Hidden,
    ];
    let selected = POSITIONS
        .iter()
        .position(|position| *position == ui.settings.indicator_position)
        .unwrap_or(0);
    let title = tr("Recording indicator");
    let control = pick_select(
        ui,
        p,
        "indicator",
        title,
        vec![tr("Top"), tr("Bottom"), tr("Off")],
        selected,
        |ui, index| {
            let position = POSITIONS[index];
            if ui.settings.indicator_position != position {
                ui.update(|settings| settings.indicator_position = position);
            }
        },
        layer,
    );
    let subtitle = tr("The pill that shows Hex is listening");
    icon_row(p, "indicator", &PANEL, title, Some(subtitle), control).into()
}

/// Two update channels, and Stable is the normal one: a switch for the
/// exception.
pub(super) fn dev_builds_row(ui: &Ui, p: Paint) -> CardRow {
    let shown = |ui: &Ui| {
        ui.settings
            .updates
            .channel
            .unwrap_or_else(crate::updater::build_channel)
    };
    icon_toggle_row(
        p,
        "update-channel",
        &REFRESH,
        tr("Get Dev builds"),
        tr("New builds every day. They may break"),
        shown(ui) == UpdateChannel::Dev,
        move |ui: &mut Ui| {
            let channel = if shown(ui) == UpdateChannel::Dev {
                UpdateChannel::Stable
            } else {
                UpdateChannel::Dev
            };
            if ui.update(|settings| settings.updates.channel = Some(channel)) {
                ui.send(Request::Desktop(DesktopAction::CheckForUpdates));
            }
        },
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn rows_land_in_the_group_that_names_them() {
        assert_eq!(place("dictation-shortcut").0, 0);
        assert_eq!(place("paste-last").0, 0);
        assert_eq!(place("microphone-mode").0, 1);
        assert_eq!(place("transcription-language").0, 2);
        assert_eq!(place("transcription").0, 2);
        assert_eq!(place("vocabulary").0, 3);
        assert_eq!(place("indicator").0, 4);
        assert_eq!(place("history-clear-row").0, 5);
        assert_eq!(place("update-channel").0, 6);
        assert_eq!(place("something-new").0, 7);
    }

    #[test]
    fn limited_icons_stay_on_the_groups_of_unlike_rows() {
        for key in [
            "transcription-language",
            "transcription",
            "dock-icon",
            "agent-ready",
            "agent-prompt-teach",
        ] {
            assert!(super::keeps_icon(key), "{key}");
        }
        for key in [
            "dictation-shortcut",
            "microphone",
            "microphone-mode",
            "vocabulary",
            "indicator",
            "history-clear-row",
        ] {
            assert!(!super::keeps_icon(key), "{key}");
        }
    }
}
