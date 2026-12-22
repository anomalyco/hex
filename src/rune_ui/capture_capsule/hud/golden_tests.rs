//! Resting HUD surfaces at 2×. Only the host and its inputs are fixtures.
//! No capture session, device discovery, persisted preferences or wall clock.

use rune::{Cx, El, ElementInfo, Env, Runtime, Tx, el, text::TextSystem};

use super::contract::{
    HudAction, HudDisplay, HudMeterLevel, HudPhase, HudSelection, HudSnapshot, HudWindow,
};
use super::live::{self, LiveHost, LiveState};
use super::menus::{Menu, MenuHost, MenuKind};
use super::setup::{SetupHost, SetupState, metrics};
use super::{live_view, selection, setup_view};
use crate::app_settings::RecordKind;
use crate::desktop::i18n::tr;
use crate::rune_ui::{controls::Paint, offscreen};

const SCALE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Setup,
    Options,
    MicMenu,
    CameraMenu,
    CameraFrame,
    Prompt,
    Selection,
    Live,
    Discard,
    Processing,
}

impl Scene {
    const ALL: [Self; 10] = [
        Self::Setup,
        Self::Options,
        Self::MicMenu,
        Self::CameraMenu,
        Self::CameraFrame,
        Self::Prompt,
        Self::Selection,
        Self::Live,
        Self::Discard,
        Self::Processing,
    ];

    fn size(self) -> (f32, f32) {
        match self {
            Self::Setup => (308.0, 244.0),
            Self::Options | Self::CameraFrame => (600.0, 480.0),
            Self::MicMenu | Self::CameraMenu => (560.0, 244.0),
            Self::Prompt | Self::Selection => (480.0, 360.0),
            Self::Live | Self::Discard | Self::Processing => (400.0, 124.0),
        }
    }

    #[cfg(target_os = "linux")]
    fn name(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Options => "options",
            Self::MicMenu => "mic-menu",
            Self::CameraMenu => "camera-menu",
            Self::CameraFrame => "camera-frame",
            Self::Prompt => "prompt",
            Self::Selection => "selection",
            Self::Live => "live",
            Self::Discard => "discard",
            Self::Processing => "processing",
        }
    }
}

struct Fixture {
    scene: Scene,
    hud: HudSnapshot,
    setup: SetupState,
    menu: Option<Menu>,
    live: LiveState,
}

impl MenuHost for Fixture {
    fn hud_menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }

    fn hud_menu_actions(&mut self, _: Vec<HudAction>, _: &mut Tx) {
        panic!("opening a menu must not apply a choice");
    }
}

impl SetupHost for Fixture {
    fn snapshot(&self) -> &HudSnapshot {
        &self.hud
    }

    fn setup(&self) -> &SetupState {
        &self.setup
    }

    fn setup_mut(&mut self) -> &mut SetupState {
        &mut self.setup
    }

    fn active_menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    fn windows(&self) -> &[HudWindow] {
        &[]
    }

    fn dispatch(&mut self, _: HudAction, _: &mut Tx) {
        panic!("unexpected setup command");
    }
}

impl LiveHost for Fixture {
    fn live_state(&mut self) -> &mut LiveState {
        &mut self.live
    }

    fn send(&mut self, _: HudAction, _: &mut Tx) {
        panic!("unexpected recording command");
    }
}

fn fixture(scene: Scene) -> Fixture {
    let (w, h) = scene.size();
    let bounds = [0.0, 0.0, w, h];
    let display = HudDisplay {
        id: 1,
        frame: bounds,
        visible_frame: bounds,
        scale: SCALE,
        safe_top: 0.0,
    };
    let mut hud = HudSnapshot::new(1, RecordKind::Area, HudSelection::area(display, bounds));
    hud.devices.camera_available = true;
    hud.devices.cameras = vec!["camera-1".into(), "camera-2".into()];
    hud.devices.camera_labels = vec!["Built-in camera".into(), "Studio camera".into()];
    match scene {
        Scene::Setup => {}
        Scene::MicMenu => {
            hud.devices.microphone = "Studio microphone".into();
            hud.devices.microphones = vec![hud.devices.microphone.clone()];
        }
        Scene::CameraMenu => {
            hud.devices.camera = "camera-2".into();
            hud.devices.camera_on = true;
        }
        Scene::Options | Scene::CameraFrame => hud.set_show_shortcuts(false),
        Scene::Prompt => hud.selection = HudSelection::empty_area(display),
        Scene::Selection => {
            hud.selection.frame = [40.0, 32.0, 400.0, 260.0];
            hud.devices.system_audio = true;
            hud.meters.microphone = Some(HudMeterLevel {
                peaks: [0.4, 0.8, 0.84, 0.6, 0.3],
                host_ns: 1_000_000_000,
            });
            hud.meters.system_audio = Some(HudMeterLevel {
                peaks: [0.2, 0.3, 0.45, 0.2, 0.1],
                host_ns: 1_000_000_000,
            });
        }
        Scene::Live | Scene::Discard | Scene::Processing => {
            hud.phase = if scene == Scene::Processing {
                HudPhase::Processing
            } else {
                HudPhase::Recording
            };
            hud.devices.camera_on = true;
            hud.timer_start_host_ns = Some(3_000_000_000);
            hud.confirming_discard = scene == Scene::Discard;
        }
    }
    let mut host = Fixture {
        scene,
        hud,
        setup: SetupState::default(),
        menu: None,
        live: LiveState::default(),
    };
    host.setup.sync(&host.hud);
    if matches!(host.hud.phase, HudPhase::Recording | HudPhase::Processing) {
        let snapshot = host.hud.clone();
        live::poll(
            &mut host,
            &snapshot,
            86_000_000_000,
            true,
            &mut Tx::default(),
        );
    }
    host
}

fn view(host: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let p = Paint::new(cx.system_dark(), SCALE);
    let (w, h) = host.scene.size();
    let root = el().size(w, h).fill(p.k.c.layer_01);
    match host.scene {
        Scene::Prompt => root
            .child(selection::view(p, host, None, true))
            .child(setup_view::view(p, host, [0.0, 0.0], true)),
        Scene::Selection => root.child(selection::view(p, host, None, true)),
        Scene::Live | Scene::Discard | Scene::Processing => {
            root.child(live_view::view::<Fixture>(p, &host.hud, &host.live))
        }
        Scene::Setup | Scene::Options | Scene::MicMenu | Scene::CameraMenu | Scene::CameraFrame => {
            // Frame just the panel and its menu, leaving space for the shadow.
            let y = if matches!(host.scene, Scene::Options | Scene::CameraFrame) {
                80.0
            } else {
                24.0
            };
            let panel = [24.0, y, metrics::WIDTH, metrics::HEIGHT];
            let root = root.child(setup_view::view(p, host, [panel[0], y], true));
            match &host.menu {
                Some(menu) => root.child(menu.view::<Fixture>(
                    p,
                    &host.hud,
                    host.hud.selection.display.visible_frame,
                    panel,
                    y + host.setup.menu_anchor_y,
                )),
                None => root,
            }
        }
    }
}

fn runtime(scene: Scene, dark: bool) -> Runtime<Fixture> {
    let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut rt = offscreen::runtime(
        fixture(scene),
        view,
        scene.size(),
        Env::new(dark, SCALE),
        text,
    );
    rt.frame(0.0);
    let trigger = match scene {
        Scene::Options | Scene::CameraFrame => Some(("hud-options", MenuKind::Options)),
        Scene::MicMenu => Some(("hud-choose-mic", MenuKind::Microphone)),
        Scene::CameraMenu => Some(("hud-choose-camera", MenuKind::Camera)),
        _ => None,
    };
    if let Some((key, kind)) = trigger {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.pointer_move(0.0, 0.0);
        rt.frame(0.0);
        assert_eq!(rt.state.menu.map(|menu| menu.kind), Some(kind));
        if scene == Scene::CameraFrame {
            rt.settle_all();
            rt.frame(0.0);
            let (x, y) = rt.find("hud-menu-item-5").unwrap();
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.pointer_move(0.0, 0.0);
            rt.frame(0.0);
        }
    }
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn check_layout(scene: Scene, elements: &[ElementInfo]) {
    let find = |key: &str| {
        elements
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    };
    let get = |key: &str| find(key).unwrap_or_else(|| panic!("{scene:?}: missing {key}"));
    let visible = |key: &str| find(key).is_some_and(|e| e.opacity > 0.0);
    match scene {
        Scene::Setup | Scene::Options | Scene::MicMenu | Scene::CameraMenu | Scene::CameraFrame => {
            let panel = get("hud-setup");
            assert_eq!(&panel.rect[2..], &[260.0, 196.0]);
            assert_eq!(panel.radius, 18.0);
            assert_eq!(get("hud-area").rect[3], 36.0);
            assert_eq!(get("hud-mic").rect[3], 48.0);
            assert_eq!(&get("hud-record").rect[2..], &[260.0, 50.0]);
            assert!(visible("hud-clicks"));
            assert_eq!(
                visible("hud-keys"),
                !matches!(scene, Scene::Options | Scene::CameraFrame)
            );
            assert!(visible("hud-choose-camera"));
            assert_eq!(visible("hud-menu"), scene != Scene::Setup);
            match scene {
                Scene::Setup => {
                    assert!(!get("hud-camera").disabled);
                    assert_eq!(
                        get("hud-choose-camera").accessible_name.as_deref(),
                        Some(tr("Choose camera"))
                    );
                    for key in ["hud-camera", "hud-clicks", "hud-keys"] {
                        let dot = elements
                            .iter()
                            .find(|e| e.path.contains(key) && e.key.as_deref() == Some("dot"))
                            .unwrap();
                        assert_eq!(dot.opacity, 0.0, "{key} starts off");
                    }
                }
                Scene::Options => {
                    // The menu body and the setup trigger both use "hud-options".
                    let trigger = elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some("hud-options") && e.role == "button")
                        .unwrap();
                    assert_eq!(trigger.rect[2], 173.0);
                    assert_eq!(&get("hud-menu").rect[..3], &[292.0, 34.0, 282.0]);
                    assert!(elements.iter().any(|e| e.role == "button"
                        && e.label.as_deref() == Some(tr("Done"))
                        && e.opacity > 0.0));
                }
                Scene::MicMenu => {
                    assert_eq!(&get("hud-menu").rect[..3], &[292.0, 69.0, 244.0]);
                    assert!(visible("hud-devices") && visible("hud-menu-item-2"));
                    assert_eq!(
                        get("hud-menu-item-2").label.as_deref(),
                        Some("Studio microphone")
                    );
                }
                Scene::CameraMenu => {
                    assert_eq!(get("hud-menu").rect, [292.0, 68.0, 244.0, 168.0]);
                    assert_eq!(
                        get("hud-menu-item-3").label.as_deref(),
                        Some("Studio camera")
                    );
                }
                Scene::CameraFrame => {
                    assert!(visible("hud-option-page"));
                    for (key, name) in [
                        ("hud-menu-item-1", "Circle"),
                        ("hud-menu-item-2", "Square"),
                        ("hud-menu-item-3", "Portrait"),
                    ] {
                        assert_eq!(get(key).label.as_deref(), Some(tr(name)));
                    }
                }
                _ => unreachable!(),
            }
        }
        Scene::Prompt => {
            assert_eq!(get("hud-dim").rect, [0.0, 0.0, 480.0, 360.0]);
            let pill = get("hud-prompt");
            let [x, y, w, h] = pill.rect;
            assert_eq!([x + w / 2.0, y + h / 2.0], [240.0, 180.0]);
            assert_eq!(pill.radius, h / 2.0);
            assert_eq!(
                pill.label.as_deref(),
                Some(tr("Drag to select an area to record"))
            );
            assert!(visible("hud-drag"));
            for key in [
                "hud-outline",
                "hud-readout",
                "hud-levels",
                "hud-setup",
                "hud-record",
            ] {
                assert!(find(key).is_none(), "{key}");
            }
        }
        Scene::Selection => {
            assert!(visible("hud-width") && visible("hud-height") && visible("hud-drag"));
            assert_eq!(get("hud-readout").rect[3], 28.0);
            assert_eq!(get("hud-levels").rect, [342.0, 42.0, 88.0, 26.0]);
            for channel in ["mic", "audio"] {
                let mut bars: Vec<_> = elements
                    .iter()
                    .filter(|e| {
                        e.path.contains(channel)
                            && e.key.as_deref().is_some_and(|k| k.starts_with("bar-"))
                    })
                    .map(|e| e.rect)
                    .collect();
                bars.sort_by(|a, b| a[0].total_cmp(&b[0]));
                assert_eq!(bars.len(), 5, "{channel}");
                assert!(bars.iter().all(|r| r[2] == 1.0 && r[3] > 0.0));
                assert!(bars.windows(2).all(|pair| pair[1][0] - pair[0][0] == 3.0));
                assert!(bars[2][3] > bars[0][3]);
            }
        }
        Scene::Live | Scene::Discard => {
            assert_eq!(get("hud-live").rect, [27.0, 68.0, 346.0, 44.0]);
            assert_eq!(get("hud-finish").rect, [27.0, 68.0, 100.0, 44.0]);
            assert_eq!(get("hud-grip").rect, [347.0, 68.0, 26.0, 44.0]);
            assert!(elements.iter().any(|e| e.text.as_deref() == Some("1:23")));
            let discard = scene == Scene::Discard;
            if !discard {
                assert!(find("hud-choose-camera").is_none());
                assert_eq!(
                    get("hud-live-camera").accessible_name.as_deref(),
                    Some(tr("Turn camera off"))
                );
            }
            for key in ["hud-discard", "hud-keep", "hud-live-decision"] {
                assert_eq!(visible(key), discard, "{key}");
            }
            for control in live::Control::TOOLS {
                assert_eq!(visible(control.key()), !discard, "{control:?}");
                if !discard {
                    assert_eq!(&get(control.key()).rect[2..], &[44.0, 44.0]);
                }
            }
        }
        Scene::Processing => {
            let pill = get("hud-processing");
            assert_eq!(pill.role, "status");
            assert_eq!(pill.accessible_name.as_deref(), Some(tr("Processing…")));
            assert_eq!(pill.rect[1], 68.0);
            assert_eq!(pill.rect[3], 44.0);
            assert!((pill.rect[0] + pill.rect[2] * 0.5 - 200.0).abs() < 0.5);
            assert!((pill.radius - 14.0).abs() < 0.001, "radius {}", pill.radius);
            for key in [
                "hud-live",
                "hud-finish",
                "hud-selection",
                "hud-camera-preview",
                "hud-ink",
            ] {
                assert!(find(key).is_none(), "{key}");
            }
        }
    }
}

#[test]
fn hud_layout_and_visibility() {
    for scene in Scene::ALL {
        for dark in [false, true] {
            check_layout(scene, &runtime(scene, dark).elements());
        }
    }
}

#[test]
fn processing_host_renders_only_the_processing_pill() {
    let bounds = [0.0, 0.0, 400.0, 124.0];
    let display = HudDisplay {
        id: 1,
        frame: bounds,
        visible_frame: bounds,
        scale: SCALE,
        safe_top: 0.0,
    };
    let mut hud = HudSnapshot::new(
        1,
        RecordKind::Area,
        HudSelection::area(display, [20.0, 20.0, 200.0, 80.0]),
    );
    hud.phase = HudPhase::Processing;
    hud.devices.camera_on = true;
    hud.effects.draw = true;
    let host = super::host::Host::fixture(hud, 100);
    let mut rt = Runtime::new(
        host,
        super::host::view,
        (400.0, 124.0),
        Env::new(false, SCALE),
    );
    rt.frame(0.0);
    assert!(rt.find("hud-processing").is_some());
    for key in [
        "hud-selection",
        "hud-dim",
        "hud-outline",
        "hud-camera-preview",
        "hud-ink",
        "hud-live",
    ] {
        assert!(rt.find(key).is_none(), "{key}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn hud_v15_goldens() {
    use rune::render::Gpu;
    let Ok(gpu) = Gpu::try_new(Gpu::instance(), None) else {
        assert!(
            std::env::var_os("HEX_REQUIRE_GPU").is_none(),
            "HUD goldens require a GPU adapter"
        );
        eprintln!("skipping HUD goldens: no GPU adapter");
        return;
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut misses = Vec::new();
    for scene in Scene::ALL {
        let (w, h) = scene.size();
        let (w, h) = ((w * SCALE) as u32, (h * SCALE) as u32);
        for dark in [false, true] {
            let mut rt = runtime(scene, dark);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            let theme = if dark { "dark" } else { "light" };
            let name = format!("hud-{}-{theme}", scene.name());
            let path = folder.join(format!("{name}.png"));
            if let Err(miss) = offscreen::compare_golden(&name, &path, w, h, &pixels) {
                misses.push(miss);
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}
