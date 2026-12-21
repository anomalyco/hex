use super::super::contract::{HudCameraFrame, HudDisplay, HudOptions, HudSelection, HudVisibility};
use super::*;
use crate::app_settings::{MaxResolution, RecordKind, RecordingCodec, RecordingQuality};
use rune::{Cx, Env, KeyEvent, Mods, Runtime};

const BOUNDS: [f32; 4] = [0.0, 0.0, 960.0, 700.0];
const PANEL: [f32; 4] = [320.0, 160.0, 260.0, 196.0];

struct Fixture {
    menu: Option<Menu>,
    snapshot: HudSnapshot,
    actions: Vec<HudAction>,
}

impl MenuHost for Fixture {
    fn hud_menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }

    fn hud_menu_actions(&mut self, actions: Vec<HudAction>, _: &mut Tx) {
        for action in &actions {
            match action {
                HudAction::Option(value) => self.snapshot.apply_option(*value),
                HudAction::ShowClicks(on) => self.snapshot.set_show_clicks(*on),
                HudAction::ShowShortcuts(on) => self.snapshot.set_show_shortcuts(*on),
                HudAction::Device(_) => (),
                other => panic!("unexpected menu action: {other:?}"),
            }
        }
        self.actions.extend(actions);
    }
}

fn fixture() -> Fixture {
    let display = HudDisplay {
        id: 1,
        frame: BOUNDS,
        visible_frame: BOUNDS,
        scale: 1.0,
        safe_top: 0.0,
    };
    Fixture {
        menu: None,
        snapshot: HudSnapshot::new(1, RecordKind::Screen, HudSelection::full_display(display)),
        actions: vec![],
    }
}

fn view(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let p = Paint::new(cx.system_dark(), 1.0);
    el().size(BOUNDS[2], BOUNDS[3])
        .child(
            el().key("trigger")
                .size(36.0, 36.0)
                .role("button")
                .label("Open")
                .focusable(true),
        )
        .children(
            s.menu
                .map(|menu| menu.view::<Fixture>(p, &s.snapshot, BOUNDS, PANEL, 210.0)),
        )
}

fn open(kind: MenuKind, dark: bool) -> Runtime<Fixture> {
    let mut rt = Runtime::new(fixture(), view, (BOUNDS[2], BOUNDS[3]), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| s.menu = Some(Menu::open(kind, "trigger", tx)));
    rt.frame(0.0);
    rt
}

fn key(rt: &mut Runtime<Fixture>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(0.0);
}

fn focused(rt: &Runtime<Fixture>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.key)
        .unwrap()
}

#[test]
fn options_navigate_and_return_focus_in_both_themes() {
    for dark in [false, true] {
        let mut rt = open(MenuKind::Options, dark);
        assert_eq!(focused(&rt), item_key(0));
        key(&mut rt, Key::Enter);
        assert!(rt.state.snapshot.options.scale_to_1x);
        key(&mut rt, Key::Down);
        key(&mut rt, Key::Right);
        assert_eq!(focused(&rt), item_key(0));
        assert_eq!(rt.state.menu.unwrap().page, Some(Page::Size));
        key(&mut rt, Key::End);
        key(&mut rt, Key::Enter);
        assert_eq!(
            rt.state.snapshot.options.max_resolution,
            MaxResolution::P720
        );
        assert_eq!(focused(&rt), item_key(1));
        key(&mut rt, Key::Enter);
        key(&mut rt, Key::Left);
        assert_eq!(focused(&rt), item_key(1));
        key(&mut rt, Key::End);
        key(&mut rt, Key::Enter);
        assert!(rt.state.menu.is_none());
        assert_eq!(focused(&rt), "trigger");
    }
}

#[test]
fn pointer_picks_the_dictation_mic_and_outside_press_dismisses() {
    let mut rt = open(MenuKind::Microphone, true);
    let (x, y) = rt.find(&item_key(1)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(
        rt.state.actions,
        [HudAction::Device(HudDevice::Microphone(
            RECORD_MICROPHONE_DEFAULT.into()
        ))]
    );
    assert!(rt.state.menu.is_none());

    let mut rt = open(MenuKind::Options, false);
    rt.pointer_down(80.0, 80.0);
    rt.pointer_up(80.0, 80.0);
    rt.frame(0.0);
    assert!(rt.state.menu.is_none());
    assert!(rt.state.actions.is_empty());
}

#[test]
fn escape_from_a_subpage_closes_without_changing_options() {
    let mut rt = open(MenuKind::Options, true);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Escape);
    assert!(rt.state.actions.is_empty());
    assert!(rt.state.menu.is_none());
    assert_eq!(focused(&rt), "trigger");
}

#[test]
fn supplied_devices_keep_their_names_and_off_overrides_a_remembered_device() {
    let d = HudDevices {
        microphone: "Mic A".into(),
        microphone_on: false,
        microphones: vec![
            RECORD_MICROPHONE_DEFAULT.into(),
            "Mic A".into(),
            "".into(),
            "Mic A".into(),
        ],
        ..HudDevices::default()
    };
    let microphones = microphone_choices(&d);
    assert_eq!(microphones.len(), 3);
    assert!(microphones[0].checked);
    assert!(!microphones[2].checked);
    assert_eq!(microphones[2].value, HudDevice::Microphone("Mic A".into()));
    assert!(microphone_choices(&HudDevices::default())[1].checked);
}

#[test]
fn device_choice_closes_and_live_never_mounts_the_menu() {
    let mut rt = open(MenuKind::Microphone, false);
    rt.update(|s, _| {
        s.snapshot.devices.microphones = vec!["Mic A".into()];
    });
    rt.frame(0.0);
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.actions,
        [HudAction::Device(HudDevice::Microphone("Mic A".into()))]
    );
    assert!(rt.state.menu.is_none());
    assert_eq!(focused(&rt), "trigger");
    rt.update(|s, tx| {
        s.snapshot.phase = HudPhase::Recording;
        s.menu = Some(Menu::open(MenuKind::Microphone, "trigger", tx));
    });
    rt.frame(0.0);
    assert!(rt.find("hud-menu").is_none());
}

#[test]
fn camera_choices_send_ids_and_never_display_missing_or_duplicate_ids() {
    let mut rt = open(MenuKind::Camera, false);
    rt.update(|s, _| {
        let d = &mut s.snapshot.devices;
        d.camera_available = true;
        d.camera = "id-b".into();
        d.cameras = [
            "id-a",
            "id-b",
            "id-b",
            CAMERA_DEFAULT,
            CAMERA_NONE,
            "blank",
            "missing",
        ]
        .map(String::from)
        .into();
        d.camera_labels = ["Studio", "Studio", "Duplicate", "Default", "None", " "]
            .map(String::from)
            .into();
    });
    rt.frame(0.0);
    let d = &rt.state.snapshot.devices;
    let rows = camera_choices(d);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].value, HudDevice::Camera(CAMERA_NONE.into()));
    assert_eq!(rows[1].value, HudDevice::Camera(CAMERA_DEFAULT.into()));
    assert_eq!(rows[3].label, "Studio");
    assert!(rows[0].checked && !rows[3].checked);
    let mut enabled = d.clone();
    enabled.camera_on = true;
    let rows = camera_choices(&enabled);
    assert!(!rows[0].checked && !rows[2].checked && rows[3].checked);
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.actions,
        [HudAction::Device(HudDevice::Camera("id-b".into()))]
    );
    assert_eq!(focused(&rt), "trigger");
    rt.update(|s, tx| {
        s.snapshot.phase = HudPhase::Recording;
        s.menu = Some(Menu::open(MenuKind::Camera, "trigger", tx));
    });
    rt.frame(0.0);
    assert!(rt.find("hud-menu").is_none());
}

#[test]
fn frame_page_changes_shape_and_returns_focus_without_turning_on_camera() {
    let mut rt = open(MenuKind::Options, true);
    for _ in 0..5 {
        key(&mut rt, Key::Down);
    }
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.menu.unwrap().page, Some(Page::CameraFrame));
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.actions,
        [HudAction::Option(HudOption::CameraFrame(
            HudCameraFrame::Portrait
        ))]
    );
    assert_eq!(focused(&rt), item_key(5));
    assert!(!rt.state.snapshot.devices.camera_on);
}

#[test]
fn visibility_and_restore_never_enable_capture() {
    let mut rt = open(MenuKind::Options, true);
    rt.update(|s, _| {
        s.snapshot.set_clicks(true);
        s.snapshot.set_keystrokes(true);
        s.snapshot.options.fps = 30;
        s.snapshot.camera_frame = HudCameraFrame::Square;
    });
    rt.frame(0.0);
    key(&mut rt, Key::End);
    for _ in 0..3 {
        key(&mut rt, Key::Up);
    }
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.actions, [HudAction::ShowClicks(false)]);
    assert!(!rt.state.snapshot.effects.clicks);
    assert!(rt.state.snapshot.effects.keys);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    assert!(!rt.state.snapshot.effects.keys);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    let s = &rt.state.snapshot;
    assert_eq!(s.visibility, HudVisibility::default());
    assert_eq!(s.options, HudOptions::default());
    assert!(!s.effects.keys && !s.effects.clicks);
    assert_eq!(s.camera_frame, HudCameraFrame::Circle);
    assert!(!s.devices.camera_on);
    assert_eq!(rt.state.actions.len(), 10);
    assert_eq!(focused(&rt), item_key(8));
}

#[test]
fn pages_have_exact_choices_and_default_first() {
    let s = fixture().snapshot;
    for page in Page::ALL {
        assert_eq!(page.current(&s), page.choices()[0]);
        assert!(!page.hint().is_empty());
    }
    assert_eq!(
        Page::Size.choices(),
        [
            MaxResolution::Original,
            MaxResolution::P1440,
            MaxResolution::P1080,
            MaxResolution::P720
        ]
        .map(HudOption::MaxResolution)
    );
    assert_eq!(Page::Rate.choices(), [60, 30].map(HudOption::Fps));
    assert_eq!(
        Page::Codec.choices(),
        [RecordingCodec::H264, RecordingCodec::Hevc].map(HudOption::Codec)
    );
    assert_eq!(
        Page::Quality.choices(),
        [
            RecordingQuality::High,
            RecordingQuality::Medium,
            RecordingQuality::Low
        ]
        .map(HudOption::Quality)
    );
    assert_eq!(
        Page::ALL,
        [
            Page::Size,
            Page::Rate,
            Page::Codec,
            Page::Quality,
            Page::CameraFrame
        ]
    );
    assert_eq!(
        Page::CameraFrame.choices(),
        HudCameraFrame::ALL.map(HudOption::CameraFrame)
    );
}

#[test]
fn placement_prefers_right_then_left_then_center_and_clamps_to_work_area() {
    let place = |bounds, panel| placement(MenuKind::Options, bounds, panel, 0.0, OPTIONS_H);
    assert_eq!(place(BOUNDS, PANEL), [588.0, 114.0, 282.0, OPTIONS_H]);
    assert_eq!(
        place(BOUNDS, [600.0, 10.0, 260.0, 196.0]),
        [310.0, 8.0, 282.0, OPTIONS_H]
    );
    let small = [20.0, 30.0, 400.0, 320.0];
    assert_eq!(
        place(small, [90.0, 40.0, 260.0, 196.0]),
        [79.0, 38.0, 282.0, 304.0]
    );
    let narrow = [0.0, 0.0, 400.0, 700.0];
    let devices = |y| {
        placement(
            MenuKind::Microphone,
            narrow,
            [70.0, y, 260.0, 196.0],
            y + 40.0,
            136.0,
        )
    };
    assert_eq!(devices(380.0), [78.0, 236.0, 244.0, 136.0]);
    assert_eq!(devices(20.0), [78.0, 224.0, 244.0, 136.0]);
}
