use super::*;
use crate::labs::Feature;

#[test]
fn the_sidebar_and_number_keys_put_shortcuts_between_general_and_output() {
    let mut rt = runtime("mac-settings-rows", PANE);
    assert!(rt.find("nav-shortcuts").is_none());
    assert!(shortcuts::entries(&rt.state).is_empty());

    rt.update(|ui, _| {
        Feature::KeyboardShortcuts.set(&mut ui.settings, true);
    });
    settle(&mut rt);
    let y = |key| rect(&rt, key)[1];
    assert!(y("nav-general") < y("nav-shortcuts"));
    assert!(y("nav-shortcuts") < y("nav-output"));
    tap(&mut rt, "nav-shortcuts");
    assert_eq!(rt.state.pane, Pane::Shortcuts);
    press(&mut rt, Key::Command('3'));
    assert_eq!(rt.state.pane, Pane::Output);
    press(&mut rt, Key::Command('2'));
    assert_eq!(rt.state.pane, Pane::Shortcuts);
}

#[test]
fn turning_off_either_lab_returns_to_general_and_removes_the_reference() {
    for gate in [Feature::KeyboardShortcuts, Feature::NewSettingsWindow] {
        let mut rt = runtime("mac-shortcuts", PANE);
        assert_eq!(rt.state.pane, Pane::Shortcuts);
        rt.update(move |ui, _| {
            let mut settings = ui.settings.clone();
            gate.set(&mut settings, false);
            assert!(ui.adopt(settings));
        });
        settle(&mut rt);
        assert_eq!(rt.state.pane, Pane::General);
        assert!(rt.find("nav-shortcuts").is_none());
        assert!(rt.find("shortcuts-search").is_none());
        assert!(shortcuts::entries(&rt.state).is_empty());
        press(&mut rt, Key::Command('2'));
        assert_eq!(rt.state.pane, Pane::Output);
    }
}

#[test]
fn stable_ignores_a_saved_keyboard_shortcuts_switch() {
    let _stable = crate::dev_build::pretend_stable();
    let rt = runtime("mac-shortcuts", PANE);
    assert!(rt.state.settings.labs.keyboard_shortcuts);
    assert_eq!(rt.state.pane, Pane::General);
    assert!(!Pane::Shortcuts.shown(&rt.state));
    assert!(rt.find("nav-shortcuts").is_none());
    assert!(shortcuts::entries(&rt.state).is_empty());
}

#[test]
fn slash_focuses_the_local_filter_and_escape_clears_then_blurs() {
    let mut rt = runtime("mac-shortcuts", PANE);
    let before = rt.state.settings.clone();
    // Some layouts produce a slash only while Shift is held.
    rt.key(KeyEvent {
        key: Key::Text("/".into()),
        mods: Mods {
            shift: true,
            ..Default::default()
        },
    });
    rt.frame(1.0 / 60.0);
    assert!(focused(&rt).contains("shortcuts-search"));
    assert!(rt.state.shortcuts.text.is_empty());
    press(&mut rt, Key::Text("xylophone".into()));
    assert!(rt.find("shortcuts-empty").is_some());
    press(&mut rt, Key::Text("/".into()));
    assert_eq!(rt.state.shortcuts.text, "xylophone/");
    press(&mut rt, Key::Escape);
    assert!(rt.state.shortcuts.text.is_empty());
    assert!(focused(&rt).contains("shortcuts-search"));
    assert!(rt.find("shortcuts-empty").is_none());
    press(&mut rt, Key::Escape);
    assert!(!focused(&rt).contains("shortcuts-search"));

    press(&mut rt, Key::Command('f'));
    press(&mut rt, Key::Text("/".into()));
    assert!(focused(&rt).contains("sidebar-search"));
    assert!(find_popover::sidebar::active(&rt.state));
    assert!(rt.state.shortcuts.text.is_empty());
    assert_eq!(rt.state.settings, before);
    assert_eq!(rt.state.saved, 0);
}

#[test]
fn the_filtered_scene_shows_only_matching_rows_and_can_clear_a_miss() {
    let mut rt = runtime("mac-shortcuts-filtered", PANE);
    let entries = shortcuts::entries(&rt.state);
    let query = &rt.state.shortcuts.text;
    let hits: Vec<_> = entries
        .iter()
        .filter(|e| shortcuts::matches(e, query))
        .collect();
    assert!(!hits.is_empty() && hits.len() < entries.len());
    let rows: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|row| row.test_id.as_deref() == Some("shortcut-reference"))
        .collect();
    assert_eq!(rows.len(), hits.len());
    for (row, entry) in rows.iter().zip(hits) {
        assert_eq!(row.key.as_deref(), Some(entry.id));
        assert_eq!(row.label.as_deref(), Some(tr(entry.action)));
        assert!(row.description.as_ref().is_some_and(|d| !d.is_empty()));
    }
    press(&mut rt, Key::Text("/".into()));
    press(&mut rt, Key::Text("xylophone".into()));
    assert_eq!(rt.state.shortcuts.text, "xylophone");
    tap(&mut rt, "shortcuts-clear");
    assert!(rt.state.shortcuts.text.is_empty());
    assert!(focused(&rt).contains("shortcuts-search"));
    assert!(rt.find("shortcuts-empty").is_none());
}
