use super::*;
use crate::rune_ui::accessibility_tests::runtime;
use rune::{Key, Mods, Runtime};

fn send(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn focus(rt: &Runtime<Ui>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .map(|e| e.path)
}

struct RestoreLanguage;

impl Drop for RestoreLanguage {
    fn drop(&mut self) {
        crate::desktop::i18n::apply(Some("en"));
    }
}

/// Shows `pane` as a result would.
fn show(rt: &mut Runtime<Ui>, pane: Pane) {
    rt.update(move |ui, tx| {
        ui.close_modal();
        ui.select_pane(pane, tx);
        if pane == Pane::Meetings {
            meetings::select_view(ui, meetings::View::Settings, tx);
        }
    });
    rt.settle_all();
    rt.frame(0.0);
}

/// Rows that show the person's own things or a status, not a setting:
/// the next meetings on their calendar, each keyboard input source and
/// coding agent on this computer, and status lines.
fn not_a_setting(key: &str) -> bool {
    let numbered = |prefix: &str| {
        key.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    numbered("upcoming")
        || numbered("input-source")
        || (key.starts_with("agent-") && !key.starts_with("agent-prompt"))
        || matches!(key, "opencode-unavailable" | "scrawl-running-row")
}

/// The heading of the section a row at `path` sits in, if any.
fn section_of<'a>(path: &str, headings: &'a [(String, String)]) -> Option<&'a str> {
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).rev().find_map(|end| {
        let prefix = parts[..end].join("/");
        headings
            .iter()
            .find(|(at, _)| {
                *at == format!("{prefix}/header") || *at == format!("{prefix}/header-row/header")
            })
            .map(|(_, title)| title.as_str())
    })
}

#[test]
fn every_settings_row_can_be_found_by_its_title_and_section() {
    let mut problems = std::collections::BTreeSet::new();
    for (scene, _) in crate::rune_ui::SCENES
        .iter()
        .filter(|(name, _)| *name != "live")
    {
        let mut rt = runtime(scene);
        for pane in labs::main_panes(&rt.state) {
            show(&mut rt, pane);
            let index = entries(&rt.state);
            let elements = rt.elements();
            let headings: Vec<(String, String)> = elements
                .iter()
                .filter(|e| e.role == "heading")
                .filter_map(|e| Some((e.path.clone(), e.text.clone().or(e.label.clone())?)))
                .collect();
            for row in elements
                .iter()
                .filter(|e| e.test_id.as_deref() == Some(controls::SETTING_ROW))
            {
                let key = row.key.as_deref().unwrap_or_default();
                if not_a_setting(key) {
                    continue;
                }
                let found: Vec<&Entry> = index
                    .iter()
                    .filter(|e| matches!(e.link, Link::Setting(_, k) if k == key))
                    .collect();
                // Search takes a key's name where the row shows its symbol:
                // nobody types ⌥ into a search field.
                let title = row
                    .label
                    .as_deref()
                    .unwrap_or_default()
                    .replace('⌃', "Control")
                    .replace('⌥', "Option")
                    .replace('⇧', "Shift")
                    .replace('⌘', "Command");
                let title = title.as_str();
                if found.is_empty() {
                    problems.insert(format!(
                        "{pane:?} › {key} ({title:?}) has no entry ({scene})"
                    ));
                    continue;
                }
                // Rows of a feature that is off lead to where it turns on.
                if found.iter().any(|e| e.off.is_some()) {
                    continue;
                }
                let section = section_of(&row.path, &headings);
                if !found
                    .iter()
                    .any(|e| e.title == title && e.section == section)
                {
                    let indexed: Vec<_> = found.iter().map(|e| (e.title, e.section)).collect();
                    problems.insert(format!(
                        "{pane:?} › {key} reads {title:?} under {section:?}, indexed as {indexed:?} ({scene})"
                    ));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "settings rows search can't find as they read:\n{}",
        problems.into_iter().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn indexed_settings_focus_their_own_control_without_saving() {
    for scene in [
        "mac-settings",
        "windows-settings",
        "portal",
        "commands",
        "meetings-settings",
        "meetings-off",
        #[cfg(hex_capture)]
        "mac-annotate",
        #[cfg(hex_capture)]
        "mac-scrawl-off",
    ] {
        let mut rt = runtime(scene);
        let before = rt.state.settings.clone();
        let writes = rt.state.saved;
        for entry in entries(&rt.state) {
            let target = match entry.link {
                Link::Setting(_, row) => row,
                Link::Pane(pane) => pane.key(),
                Link::Lab(_) => continue,
            };
            let link = entry.link;
            rt.update(move |ui, tx| {
                assert!(reveal(ui, tx, link), "{scene}: {link:?} didn't open");
            });
            rt.settle_all();
            rt.frame(0.0);
            // A row whose control can't take focus (a status, a command to
            // bind) is shown instead.
            let reachable = rt
                .elements()
                .iter()
                .any(|e| e.focusable && e.path.split('/').any(|part| part == target));
            if reachable {
                let path = focus(&rt).unwrap_or_default();
                assert!(
                    path.split('/').any(|part| part == target),
                    "{scene}: {target} focused {path}"
                );
            } else {
                assert!(rt.find(target).is_some(), "{scene}: {target} isn't shown");
            }
            assert!(rt.state.capture == settings::Capture::Idle);
            assert!(rt.state.settings == before);
            assert_eq!(rt.state.saved, writes);
        }
    }
}

fn top(all: &[Entry], query: &str) -> Option<Link> {
    rank(all, query).first().map(|e| e.link)
}

#[cfg(all(target_os = "macos", hex_capture))]
#[test]
fn capture_shortcuts_focus_their_own_recorders_without_editing() {
    let mut rt = runtime("mac-screenshots");
    rt.state.settings.labs.capture = true;
    rt.invalidate();
    rt.settle_all();
    rt.frame(0.0);
    let before = rt.state.settings.clone();
    let all = entries(&rt.state);
    for (title, key, recorder, alias) in [
        (
            "Open capture toolbar",
            "screenshot-shortcut",
            "screenshot-hotkey",
            "screenshot",
        ),
        (
            "Capture area",
            "screenshot-area-shortcut",
            "screenshot-area-hotkey",
            "region hotkey",
        ),
    ] {
        let link = Link::Setting(Pane::Capture, key);
        assert_eq!(top(&all, title), Some(link));
        let entry = all.iter().find(|entry| entry.link == link).unwrap();
        assert_eq!(entry.section, Some(tr("Shortcuts")));
        assert!(rank::hit(entry, alias).is_some());
        rt.update(move |ui, tx| assert!(reveal(ui, tx, link)));
        rt.settle_all();
        rt.frame(0.0);
        assert!(focus(&rt).unwrap_or_default().ends_with(recorder));
        assert!(rt.state.capture == settings::Capture::Idle);
        assert!(rt.state.settings == before);
    }
}

#[cfg(all(target_os = "macos", hex_capture))]
#[test]
fn searching_capture_setting_dismisses_intro() {
    let mut rt = runtime("mac-capture-intro");
    assert!(crate::rune_ui::capture::intro_shown(&rt.state));
    let link = Link::Setting(Pane::Capture, "screenshot-shortcut");
    rt.update(|ui, tx| assert!(reveal(ui, tx, link)));
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.state.settings.screenshots.intro_seen);
    assert!(rt.find("screenshot-shortcut").is_some());
}

#[test]
fn old_names_and_other_words_find_their_rows() {
    let rt = runtime("mac-settings");
    let all = entries(&rt.state);
    let general = |key| Some(Link::Setting(Pane::General, key));
    assert_eq!(top(&all, "hotkey"), general("dictation-shortcut"));
    assert_eq!(
        top(&all, "history retention"),
        general("history-retention-row")
    );
    assert_eq!(top(&all, "clear history"), general("history-clear-row"));
    assert_eq!(top(&all, "sound volume"), general("sound-set"));
    let startup: Vec<Link> = rank(&all, "startup").into_iter().map(|e| e.link).collect();
    assert!(startup.contains(&Link::Setting(Pane::General, "launch-at-login")));
    // A pane is a result of its own.
    assert_eq!(top(&all, "history"), Some(Link::Pane(Pane::History)));
}

#[test]
fn english_words_find_rows_in_another_interface_language() {
    let _restore = RestoreLanguage;
    let rt = runtime("mac-settings");
    crate::desktop::i18n::apply(Some("de"));
    let all = entries(&rt.state);
    // "Hex Microphone" keeps its name in German, so it reads as a match;
    // the German Mikrofon row follows as the first English hit.
    let mic: Vec<Link> = rank(&all, "mic").iter().take(2).map(|e| e.link).collect();
    assert!(
        mic.contains(&Link::Setting(Pane::General, "microphone")),
        "{mic:?}"
    );
    assert_eq!(
        top(&all, "Mikrofon"),
        Some(Link::Setting(Pane::General, "microphone"))
    );
    assert_eq!(
        top(&all, "hotkey"),
        Some(Link::Setting(Pane::General, "dictation-shortcut"))
    );
}

#[test]
fn settings_of_a_feature_that_is_off_lead_to_turning_it_on() {
    let mut rt = runtime("meetings-off");
    let before = rt.state.settings.clone();
    let all = entries(&rt.state);
    let summaries = rank(&all, "summaries")[0].clone();
    assert_eq!(summaries.title, "Summaries");
    assert_eq!(summaries.off, Some("Meetings is off"));
    assert_eq!(
        summaries.link,
        Link::Setting(Pane::Meetings, "meetings-turn-on")
    );
    // A row the setup screen already has leads there.
    let calls = rank(&all, "calls")[0].clone();
    assert_eq!(
        calls.link,
        Link::Setting(Pane::Meetings, "setup-call-start")
    );
    rt.update(move |ui, tx| {
        reveal(ui, tx, summaries.link);
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(
        focus(&rt)
            .unwrap_or_default()
            .ends_with("/meetings-turn-on")
    );
    assert!(rt.state.settings == before);
}

/// Typing in a Labs text field that is still waiting to be saved.
fn make_draft(ui: &mut Ui) {
    ui.lab_store.signature = TextEdit::new("Sent with Hex".to_owned());
    ui.lab_store.signature_synced = true;
    assert!(ui.drafted() != ui.settings);
}

#[test]
fn a_draft_waiting_to_save_keeps_the_search_open_and_says_why() {
    let mut rt = runtime("mac-settings");
    send(&mut rt, Key::Command('k'));
    rt.update(|ui, _| make_draft(ui));
    send(&mut rt, Key::Text("Microphone".into()));
    send(&mut rt, Key::Enter);
    assert!(rt.state.find.open && rt.state.find.blocked);
    assert!(rt.find("find-blocked").is_some());
}

#[test]
fn typing_yolo_and_return_only_reveals_its_off_switch() {
    let mut rt = runtime("mac-settings");
    let before = rt.state.settings.clone();
    send(&mut rt, Key::Command('k'));
    send(&mut rt, Key::Text("YOLO".into()));
    assert_eq!(results(&rt.state.find)[0].title, "YOLO mode");
    send(&mut rt, Key::Enter);
    assert!(rt.state.labs_open && !rt.state.find.open);
    assert!(focus(&rt).unwrap_or_default().ends_with("/lab-yolo-mode"));
    assert!(rt.state.settings == before);
    assert_eq!(rt.state.saved, 0);
}

#[test]
fn find_restores_focus_and_respects_local_search() {
    let mut rt = runtime("mac-settings");
    send(&mut rt, Key::Tab);
    let initial = focus(&rt);
    assert!(initial.is_some());
    send(&mut rt, Key::Command('f'));
    assert!(rt.state.find.open);
    send(&mut rt, Key::Escape);
    assert_eq!(focus(&rt), initial);
    rt.update(|ui, tx| labs::reveal(ui, &Default::default(), tx));
    rt.frame(0.0);
    send(&mut rt, Key::Command('f'));
    assert!(rt.state.lab_store.search.focused);
    send(&mut rt, Key::Command('k'));
    assert!(!rt.state.find.open);
}

#[test]
fn an_old_opt_in_is_ignored_without_changing_other_labs() {
    let settings: AppSettings = serde_json::from_value(
        serde_json::json!({"labs": {"settings_search":true,"appearance":true}}),
    )
    .unwrap();
    let labs = &serde_json::to_value(settings).unwrap()["labs"];
    assert_eq!(labs["appearance"], true);
    assert!(labs.get("settings_search").is_none());
}

#[test]
fn recorder_and_modal_keep_their_keys() {
    let mut recording = runtime("mac-settings-recording");
    send(&mut recording, Key::Command('k'));
    assert!(!recording.state.find.open);
    let mut dialog = runtime("mac-settings");
    let (x, y) = dialog.find("shortcut-mode-control").unwrap();
    dialog.pointer_down(x, y);
    dialog.pointer_up(x, y);
    dialog.frame(0.0);
    assert!(dialog.state.is_modal(Modal::Explainer));
    send(&mut dialog, Key::Command('k'));
    assert!(dialog.state.is_modal(Modal::Explainer) && !dialog.state.find.open);
}

#[test]
fn an_unavailable_shortcut_is_not_a_setting_hit() {
    let rt = runtime("mac-settings");
    let second = Link::Setting(Pane::General, "second-dictation-shortcut");
    assert!(!entries(&rt.state).iter().any(|e| e.link == second));
    // People can still find the lab that offers it, without enabling it.
    assert!(entries(&rt.state).iter().any(|e| e.link
        == Link::Lab(labs::Lab::Feature(
            crate::labs::Feature::SecondDictationShortcut
        ))));
}

#[cfg(hex_capture)]
#[test]
fn annotate_only_lists_when_the_store_has_its_card() {
    let mut rt = runtime("mac-scrawl");
    let lab = Link::Lab(labs::Lab::Annotate);
    assert!(entries(&rt.state).iter().any(|e| e.link == lab));
    let before = rt.state.settings.clone();
    rt.update(move |ui, tx| {
        reveal(ui, tx, lab);
    });
    rt.frame(0.0);
    assert!(focus(&rt).unwrap_or_default().ends_with("/lab-annotate"));
    assert!(rt.state.settings == before);
    rt.state.platform.scrawl = None;
    assert!(!entries(&rt.state).iter().any(|e| e.link == lab));
}

/// The sidebar's field, with Labs › New settings window on.
fn sidebar_runtime() -> Runtime<Ui> {
    let mut rt = runtime("mac-sidebar-search-idle");
    rt.frame(0.0);
    rt
}

#[test]
fn the_sidebar_field_takes_command_f_and_its_results_replace_the_navigation() {
    let mut rt = sidebar_runtime();
    assert!(rt.find("find-settings").is_none());
    assert!(rt.find("nav").is_some());
    send(&mut rt, Key::Command('f'));
    assert!(!rt.state.find.open, "the popover stays closed");
    assert!(rt.state.find.sidebar.field.focused);
    send(&mut rt, Key::Text("mic".into()));
    assert!(rt.find("nav").is_none());
    assert!(rt.find("sidebar-results").is_some());
    assert_eq!(
        rt.elements()
            .iter()
            .find(|e| e.path.ends_with("/sidebar-result-0"))
            .and_then(|e| e.label.clone())
            .as_deref(),
        Some("Microphone, Microphone")
    );
    // The first Escape clears, the next leaves the field.
    send(&mut rt, Key::Escape);
    assert!(rt.find("nav").is_some());
    assert!(rt.state.find.sidebar.field.focused);
    send(&mut rt, Key::Escape);
    assert!(!rt.state.find.sidebar.field.focused);
}

#[test]
fn command_k_keeps_the_popover_beside_the_sidebar_field() {
    let mut rt = sidebar_runtime();
    send(&mut rt, Key::Command('k'));
    assert!(rt.state.find.open);
    assert!(!rt.state.find.sidebar.field.focused);
    assert!(rt.find("find-popover").is_some());
    assert!(rt.find("nav").is_some(), "the navigation stays");
    send(&mut rt, Key::Escape);
    assert!(!rt.state.find.open);
    // In Labs, ⌘F keeps searching labs.
    rt.update(|ui, tx| labs::reveal(ui, &Default::default(), tx));
    rt.frame(0.0);
    send(&mut rt, Key::Command('f'));
    assert!(rt.state.lab_store.search.focused);
    assert!(!rt.state.find.sidebar.field.focused);
}

#[test]
fn a_sidebar_result_opens_its_row_and_the_results_stay() {
    let mut rt = sidebar_runtime();
    let before = rt.state.settings.clone();
    send(&mut rt, Key::Command('f'));
    send(&mut rt, Key::Text("vocab".into()));
    send(&mut rt, Key::Enter);
    assert!(
        focus(&rt)
            .unwrap_or_default()
            .split('/')
            .any(|part| part == "vocabulary")
    );
    assert!(rt.find("sidebar-results").is_some());
    assert_eq!(
        rt.state.find.sidebar.picked.map(|(link, _)| link),
        Some(Link::Setting(Pane::General, "vocabulary"))
    );
    assert_eq!(landing(&rt.state), Some("vocabulary"));
    assert!(rt.state.settings == before);
    assert_eq!(rt.state.saved, 0);
}

#[test]
fn sidebar_shortcut_results_follow_visibility_and_reveal_the_unfiltered_row() {
    use crate::labs::Feature;

    let mut rt = sidebar_runtime();
    assert!(catalog::shortcut_hits(&rt.state, "⇧").is_empty());
    rt.update(|ui, _| {
        Feature::KeyboardShortcuts.set(&mut ui.settings, true);
        ui.shortcuts.replace_text("xylophone");
    });
    let before = rt.state.settings.clone();
    let query = "⌘K";
    let hits = catalog::shortcut_hits(&rt.state, query);
    let Link::Setting(Pane::Shortcuts, key) = hits[0].link else {
        panic!("a shortcut result must lead to its own row");
    };
    assert!(catalog::shortcut_hits(&rt.state, "").is_empty());
    send(&mut rt, Key::Command('f'));
    send(&mut rt, Key::Text(query.into()));
    send(&mut rt, Key::Enter);
    assert_eq!(rt.state.pane, Pane::Shortcuts);
    assert!(rt.state.shortcuts.text.is_empty());
    assert!(rt.find(key).is_some());
    assert_eq!(landing(&rt.state), Some(key));
    assert!(sidebar::active(&rt.state));
    assert!(rt.state.settings == before);
    assert_eq!(rt.state.saved, 0);

    let _stable = crate::dev_build::pretend_stable();
    assert!(catalog::shortcut_hits(&rt.state, query).is_empty());
    rt.update(move |ui, tx| {
        assert!(!reveal(ui, tx, Link::Setting(Pane::Shortcuts, key)));
    });
}

#[test]
fn arrows_wrap_through_the_sidebar_results() {
    let mut rt = sidebar_runtime();
    send(&mut rt, Key::Command('f'));
    send(&mut rt, Key::Text("mic".into()));
    let count = sidebar::tests_count(&rt.state);
    assert!(count > 1);
    send(&mut rt, Key::Up);
    assert_eq!(sidebar::tests_highlight(&rt.state), Some(count - 1));
    send(&mut rt, Key::Down);
    assert_eq!(sidebar::tests_highlight(&rt.state), Some(0));
}

#[test]
fn labs_stop_at_three_and_show_all_opens_labs_with_the_query() {
    let mut rt = sidebar_runtime();
    send(&mut rt, Key::Command('f'));
    send(&mut rt, Key::Text("paste".into()));
    let labs = rank(&entries(&rt.state), "paste")
        .iter()
        .filter(|e| matches!(e.link, Link::Lab(_)))
        .count();
    assert!(labs > 3, "only {labs} labs mention paste");
    let words = format!("Show all {labs} labs");
    let show_all = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some(words.as_str()))
        .expect("Show all labs");
    let (x, y) = (
        show_all.rect[0] + show_all.rect[2] / 2.0,
        show_all.rect[1] + show_all.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.state.labs_open);
    assert_eq!(rt.state.lab_store.search.text, "paste");
}

#[test]
fn show_all_labs_waits_for_unsaved_drafts() {
    let mut rt = sidebar_runtime();
    send(&mut rt, Key::Command('f'));
    send(&mut rt, Key::Text("paste".into()));
    rt.update(|ui, _| make_draft(ui));
    let all = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.label
                .as_deref()
                .is_some_and(|s| s.starts_with("Show all "))
        })
        .unwrap();

    let (x, y) = (
        all.rect[0] + all.rect[2] / 2.0,
        all.rect[1] + all.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(!rt.state.labs_open);
    assert!(rt.state.find.blocked);
    assert_eq!(rt.state.saved, 0);
}

#[test]
fn expanding_labs_keeps_the_sidebar_matches_in_every_language() {
    let _restore = RestoreLanguage;
    for language in ["en", "de"] {
        let mut rt = sidebar_runtime();
        crate::desktop::i18n::apply(Some(language));
        let hits: Vec<labs::Lab> = rank(&entries(&rt.state), "mic")
            .into_iter()
            .filter_map(|entry| match entry.link {
                Link::Lab(lab) => Some(lab),
                _ => None,
            })
            .collect();
        assert!(hits.len() > 3);
        rt.update(|ui, tx| {
            labs::reveal(
                ui,
                &labs::LabsLink {
                    search: Some("mic".into()),
                    ..Default::default()
                },
                tx,
            )
        });
        rt.frame(0.0);
        for lab in hits {
            let key = format!("lab-{}", lab.id());
            assert!(rt.find(&key).is_some(), "{language}: {key} disappeared");
        }
    }
}

/// What one letter finds, in English and German, for deciding whether
/// search starts at the first letter: `scripts/check one_letter -- --ignored --nocapture`.
#[test]
#[ignore = "a report, not a check"]
fn one_letter_report() {
    let _restore = RestoreLanguage;
    for language in ["en", "de"] {
        let rt = runtime("mac-settings");
        crate::desktop::i18n::apply(Some(language));
        let all = entries(&rt.state);
        println!("## {language}: {} entries", all.len());
        for letter in 'a'..='z' {
            let hits = rank(&all, &letter.to_string());
            let first: Vec<_> = hits.iter().take(5).map(|e| e.title).collect();
            println!("{letter} {:>3}  {}", hits.len(), first.join(" · "));
        }
    }
}
