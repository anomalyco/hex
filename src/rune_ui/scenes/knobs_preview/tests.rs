use rune::text::TextSystem;
use rune::{Env, Runtime};

use crate::rune_ui::*;

const SIZE: (f32, f32) = (980.0, 2000.0);

fn runtime(scene: &str) -> Runtime<Ui> {
    let mut state = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    let (_, apply) = SCENES
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"));
    apply(&mut state);
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut rt = offscreen::runtime(state, view, SIZE, env, text);
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn settle(rt: &mut Runtime<Ui>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn tap(rt: &mut Runtime<Ui>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn preview_scene_exposes_capture_screenshots_and_annotate_with_fixture_state() {
    let mut rt = runtime("mac-settings-rows-knobs");
    assert!(rt.state.settings.labs.new_settings_window);
    assert!(rt.state.settings.capture.enabled);
    assert!(rt.state.settings.labs.screenshots);
    assert!(
        rt.state
            .platform
            .scrawl
            .as_ref()
            .is_some_and(|view| view.screen_recording),
        "fixture preview shows its scripted Screen Recording grant"
    );
    assert!(
        rt.state.captures.fixture,
        "the preview uses fixture captures, never real history"
    );
    let fixture_entries = rt.state.captures.entries.clone();
    assert_eq!(fixture_entries.len(), 4);
    assert!(
        fixture_entries
            .iter()
            .any(|entry| entry.title().contains("send button overlaps")),
        "fixture history includes sample captures and annotations"
    );
    let initial = rt.state.settings.clone();
    #[cfg(target_os = "macos")]
    let (nav, hidden) = ("nav-capture", "nav-annotate");
    #[cfg(not(target_os = "macos"))]
    let (nav, hidden) = ("nav-annotate", "nav-capture");
    assert!(rt.find(nav).is_some());
    assert!(rt.find(hidden).is_none());
    tap(&mut rt, nav);
    assert_eq!(rt.state.pane, Pane::Annotate);
    assert!(rt.find("captures-list").is_some());
    assert!(rt.state.captures.fixture);
    assert_eq!(rt.state.captures.entries, fixture_entries);

    #[cfg(target_os = "macos")]
    {
        tap(&mut rt, "capture-view/segment1");
        assert_eq!(rt.state.pane, Pane::Screenshots);
        assert!(rt.find("choose-screenshot-folder").is_some());
        assert!(rt.find("screenshot-shortcut").is_some());
        tap(&mut rt, "capture-view/segment2");
        assert_eq!(rt.state.pane, Pane::Annotate);
        assert_eq!(rt.state.captures.view, scrawl::View::Settings);
        assert!(rt.find("annotate-settings-scroll").is_some());
        tap(&mut rt, "capture-view/segment0");
        assert_eq!(rt.state.captures.view, scrawl::View::Annotations);
    }
    #[cfg(not(target_os = "macos"))]
    {
        tap(&mut rt, "annotate-view/segment1");
        assert_eq!(rt.state.captures.view, scrawl::View::Settings);
        assert!(rt.find("annotate-settings-scroll").is_some());
    }

    assert!(
        rt.state.captures.fixture && rt.state.captures.entries == fixture_entries,
        "polling and navigation keep the fixture capture history"
    );
    assert!(
        initial == rt.state.settings,
        "navigation never edits settings"
    );
    assert!(
        matches!(&rt.state.service, Service::Fixture(sent) if sent.is_empty()),
        "fixture scene sends no requests"
    );
}

#[test]
fn the_regular_settings_scene_keeps_capture_out_of_its_fixture() {
    let rt = runtime("mac-settings-rows");
    assert!(rt.state.platform.scrawl.is_none());
    assert!(!rt.state.settings.labs.screenshots);
    assert!(rt.find("nav-capture").is_none());
    assert!(rt.find("nav-annotate").is_none());
    assert!(rt.find("nav-screenshots").is_none());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn stable_builds_do_not_get_the_combined_screenshots_pane_from_the_fixture() {
    let _stable = crate::dev_build::pretend_stable();
    let rt = runtime("mac-settings-rows-knobs");
    assert!(rt.find("nav-capture").is_none());
    assert!(rt.find("nav-screenshots").is_none());
    assert!(rt.find("nav-annotate").is_some());
}
