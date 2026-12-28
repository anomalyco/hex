use std::path::PathBuf;

use rune::Tx;

use super::*;

thread_local! {
    /// What the editor lent or gave back, for a test standing in for the
    /// stack's overlay.
    pub(super) static LENT: std::cell::RefCell<Vec<(u64, Lent)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Cards the editor dismissed after a copy (Capture › Screenshots › Close editor after copy).
    pub(super) static DISMISSED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn shot(size: [u32; 2]) -> Shot {
    let images = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = images.rgba(
        size[0],
        size[1],
        vec![128; (size[0] * size[1] * 4) as usize],
    );
    image.wait().unwrap();
    Shot {
        path: PathBuf::from("/tmp/Hex Screenshot.png"),
        image,
        size,
        full_size: Some(size),
        scale: 1.0,
        recording: None,
    }
}

/// A desktop-ish shot: a light window on a backdrop of `hue` (0 blue, 1
/// green, 2 violet).
fn desktop(size: [u32; 2], hue: u8) -> Shot {
    let [w, h] = size;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let window = x > w / 6 && x < w * 5 / 6 && y > h / 5 && y < h * 4 / 5;
            let bar = window && y < h / 5 + h / 14;
            let (a, b) = ((60 * x / w) as u8, (50 * y / h) as u8);
            rgba.extend(match (window, bar) {
                (true, true) => [222, 222, 226, 255],
                (true, false) => [250, 250, 250, 255],
                _ => match hue {
                    1 => [40 + a, 150 + b, 110, 255],
                    2 => [120 + a, 80 + b, 190, 255],
                    _ => [40 + a, 90 + b, 180, 255],
                },
            });
        }
    }
    golden_shot(size, rgba)
}

fn golden_shot(size: [u32; 2], rgba: Vec<u8>) -> Shot {
    let images = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = images.rgba(size[0], size[1], rgba);
    image.wait().unwrap();
    while image.pixels().size() == (0, 0) {
        std::thread::yield_now();
    }
    Shot {
        path: PathBuf::from("/tmp/Hex Screenshot.png"),
        image,
        size,
        full_size: Some(size),
        scale: 1.0,
        recording: None,
    }
}

fn recording(mut shot: Shot) -> Shot {
    shot.path = PathBuf::from("/tmp/Hex Recording.mov");
    shot.recording = Some(Recording {
        duration_ms: 12_400,
        bytes: Some(12_000_000),
        has_audio: true,
        words: Vec::new(),
    });
    shot
}

fn silent_recording() -> Shot {
    let mut shot = desktop([720, 720], 0);
    shot.path = PathBuf::from("/tmp/Hex Silent Recording.mov");
    shot.recording = Some(Recording {
        duration_ms: 15_000,
        bytes: Some(867_000),
        has_audio: false,
        words: Vec::new(),
    });
    shot
}

fn copied(shot: Shot) -> Cards {
    let note = files::copied_note(shot.recording.is_some());
    let mut cards = Cards::one(shot, true);
    let id = cards.cards[0].id;
    cards.note(id, note.into(), &mut Tx::default());
    cards
}

/// A portrait screenshot, a landscape movie with audio and a silent square movie.
fn stack() -> Cards {
    Cards::still(
        vec![
            desktop([390, 844], 1),
            recording(desktop([1280, 720], 2)),
            silent_recording(),
        ],
        STACK_SCREEN,
        None,
    )
}

/// Exactly three cards, two gaps and the top and bottom screen insets.
const STACK_SCREEN: (f32, f32) = (420.0, 504.0);

fn render(gpu: &rune::render::Gpu, cards: Cards, dark: bool) -> (u32, u32, Vec<u8>) {
    let screen = cards.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        screen,
        rune::Env {
            system_dark: dark,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);
    let (w, h) = ((screen.0 * 2.0) as u32, (screen.1 * 2.0) as u32);
    let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
    let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
    renderer.upload_images(&gpu.device, &gpu.queue, &mut rt.images);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        &mut rt.text.atlas,
        &rt.instances,
        (w, h),
    );
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, rt.clear_color());
    target.copy(&mut encoder);
    gpu.queue.submit([encoder.finish()]);
    (w, h, target.read(&gpu.device))
}

/// Card shapes, actions, recording badges, copy feedback and the mixed stack
/// against `tests/golden/screenshot-thumbnail-*.png`;
/// `HEX_UPDATE_GOLDENS=1` rewrites them and `HEX_GOLDEN_RENDERS` also
/// writes them there. Without a GPU adapter it skips. Checked on Linux
/// only, like every golden.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
fn thumbnail_goldens() {
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping screenshot thumbnail golden: no GPU adapter");
        return;
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut misses = Vec::new();
    for name in [
        "rest",
        "portrait",
        "ultrawide",
        "hover",
        "hover-black",
        "copied",
        "recording",
        "recording-hover",
        "recording-copied",
        "recording-silent",
        "stack",
    ] {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let name_theme = format!("screenshot-thumbnail-{name}-{theme}");
            let screenshot = || desktop([1440, 900], 0);
            let movie = || recording(desktop([1280, 720], 2));
            let cards = match name {
                "rest" => Cards::one(screenshot(), false),
                "portrait" => Cards::one(desktop([390, 844], 1), false),
                "ultrawide" => Cards::one(desktop([1600, 400], 2), false),
                "hover" => Cards::one(screenshot(), true),
                "hover-black" => {
                    // Fill the entire card with opaque black, including behind Trash.
                    let black = golden_shot([408, 288], [0, 0, 0, 255].repeat(408 * 288));
                    Cards::one(black, true)
                }
                "copied" => copied(screenshot()),
                "recording" => Cards::one(movie(), false),
                "recording-hover" => Cards::one(movie(), true),
                "recording-copied" => copied(movie()),
                "recording-silent" => Cards::one(silent_recording(), false),
                "stack" => stack(),
                _ => unreachable!("unknown thumbnail fixture {name}"),
            };
            let (w, h, pixels) = render(&gpu, cards, dark);
            let path = folder.join(format!("{name_theme}.png"));
            if let Err(miss) =
                crate::rune_ui::offscreen::compare_golden(&name_theme, &path, w, h, &pixels)
            {
                misses.push(miss);
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

/// `HEX_SCREENSHOT_FRAMES=<folder>` writes, at 60 fps and dark, a card
/// growing in from a window shot's rectangle and leaving (`thumbnail/`),
/// and three captures landing one after another, the older cards making
/// room, then the middle one closing (`stack/`). Without the variable or
/// a GPU adapter it does nothing.
#[test]
fn thumbnail_frames() {
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_FRAMES") else {
        return;
    };
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    // A window shot from the middle of the display: the card grows in from
    // that rectangle.
    frames(
        &gpu,
        &folder.join("thumbnail"),
        PREVIEW,
        150,
        |index, rt| match index {
            12 => rt.update(|s: &mut Cards, tx| {
                s.push(
                    desktop([1440, 900], 0),
                    Some([120.0, 90.0, 260.0, 170.0]),
                    None,
                );
                tx.animated();
            }),
            110 => rt.update(|s: &mut Cards, tx| {
                let id = s.cards[0].id;
                s.close(id, tx);
            }),
            _ => {}
        },
    );
    frames(
        &gpu,
        &folder.join("stack"),
        STACK_SCREEN,
        240,
        |index, rt| match index {
            10 => rt.update(|s: &mut Cards, tx| {
                s.push(
                    desktop([1200, 900], 1),
                    Some([40.0, 60.0, 200.0, 150.0]),
                    None,
                );
                tx.animated();
            }),
            60 => rt.update(|s: &mut Cards, tx| {
                s.push(recording(desktop([1440, 900], 2)), None, None);
                tx.animated();
            }),
            110 => rt.update(|s: &mut Cards, tx| {
                s.push(
                    desktop([1440, 900], 0),
                    Some([60.0, 200.0, 300.0, 190.0]),
                    None,
                );
                tx.animated();
            }),
            190 => rt.update(|s: &mut Cards, tx| {
                let id = s.cards[1].id;
                s.close(id, tx);
            }),
            _ => {}
        },
    );
}

/// `count` frames of an empty stack on a `screen`-sized display, after
/// `step` changes it at each frame's index, to `out`.
fn frames(
    gpu: &rune::render::Gpu,
    out: &std::path::Path,
    screen: (f32, f32),
    count: usize,
    step: impl Fn(usize, &mut rune::Runtime<Cards>),
) {
    std::fs::create_dir_all(out).unwrap();
    let cards = Cards {
        screen,
        ..Cards::default()
    };
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        screen,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    let (w, h) = ((screen.0 * 2.0) as u32, (screen.1 * 2.0) as u32);
    let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
    let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
    for index in 0..=count {
        step(index, &mut rt);
        rt.frame(1.0 / 60.0);
        let pixels = crate::rune_ui::offscreen::paint(gpu, &mut renderer, &target, &mut rt);
        rune::render::write_png(&out.join(format!("{index:04}.png")), w, h, &pixels).unwrap();
    }
}

#[test]
fn the_card_size_is_independent_of_the_capture_shape() {
    for size in [[1600, 400], [300, 900], [204, 144], [32, 32]] {
        assert_eq!(card_size(&shot(size)), (204.0, 144.0), "{size:?}");
    }
}

#[test]
fn a_card_stays_until_its_closed() {
    let mut cards = Cards::one(shot([800, 600]), false);
    let mut tx = Tx::default();
    step(&mut cards, 0.0, &mut tx, false);
    step(&mut cards, 3_600.0, &mut tx, false);
    assert_eq!(cards.cards.len(), 1);
    let id = cards.cards[0].id;
    cards.close(id, &mut tx);
    assert!(cards.cards.is_empty());
}

#[test]
fn auto_close_closes_only_a_card_left_alone() {
    // The newest, in the corner, has the pointer on it; the older one above
    // it is left alone.
    let mut cards = Cards::still(
        vec![shot([800, 600]), shot([800, 600])],
        (800.0, 600.0),
        Some(1),
    );
    let newest = cards.cards[1].id;
    let mut tx = Tx::default();
    step(&mut cards, 0.0, &mut tx, true);
    step(&mut cards, AUTO_CLOSE_S - 0.1, &mut tx, true);
    assert_eq!(cards.cards.len(), 2);
    step(&mut cards, AUTO_CLOSE_S, &mut tx, true);
    assert_eq!(cards.cards.len(), 1);
    assert_eq!(cards.cards[0].id, newest);
    // Its countdown starts once the pointer leaves it.
    cards.hover(None);
    let left = 2.0 * AUTO_CLOSE_S;
    step(&mut cards, left, &mut tx, true);
    step(&mut cards, left + AUTO_CLOSE_S - 0.1, &mut tx, true);
    assert_eq!(cards.cards.len(), 1);
    step(&mut cards, left + AUTO_CLOSE_S, &mut tx, true);
    assert!(cards.cards.is_empty());
    // Both close as ✕ closes them, for Restore Last Capture.
    assert_eq!(cards.closed.len(), 2);
}

#[test]
fn the_newest_rests_in_the_corner_and_the_older_ones_above_it() {
    let mut cards = Cards::still(Vec::new(), (800.0, 600.0), None);
    let old = cards.push(shot([1440, 900]), None, None);
    let new = cards.push(shot([1440, 900]), None, None);
    let slots = cards.slots();
    let [x, y, w, h] = slots[1].1;
    assert_eq!(slots[1].0, new);
    assert_eq!((x + w, y + h), (800.0 - INSET, 600.0 - INSET));
    assert_eq!(slots[0].0, old);
    assert_eq!(slots[0].1[1] + slots[0].1[3], y - GAP);

    // Closing the newest brings the older one down into the corner.
    cards.close(new, &mut Tx::default());
    assert_eq!(cards.slots()[0].1, [x, y, w, h]);
}

#[test]
fn mixed_captures_fill_three_equal_slots_along_the_right_edge() {
    let cards = stack();
    let slots = cards.slots();
    let right = STACK_SCREEN.0 - INSET;
    assert_eq!(slots.len(), 3);
    for (index, (_, [x, y, w, h])) in slots.into_iter().enumerate() {
        assert_eq!((w, h), (204.0, 144.0));
        assert_eq!(x + w, right);
        assert_eq!(y, INSET + index as f32 * (h + GAP));
    }
}

#[test]
fn the_oldest_cards_close_once_the_stack_reaches_the_top() {
    // One point short of fitting the third card.
    let mut cards = Cards::still(Vec::new(), (STACK_SCREEN.0, STACK_SCREEN.1 - 1.0), None);
    let ids: Vec<u64> = (0..4)
        .map(|_| cards.push(shot([1440, 900]), None, None))
        .collect();
    let kept: Vec<u64> = cards.cards.iter().map(|card| card.id).collect();
    assert_eq!(kept, ids[2..]);
}

#[test]
fn a_key_goes_to_the_card_under_the_pointer_only() {
    let mut cards = Cards::still(
        vec![shot([800, 600]), shot([800, 600])],
        (800.0, 600.0),
        None,
    );
    let mut tx = Tx::default();
    let (older, newer) = (cards.cards[0].id, cards.cards[1].id);
    cards.hover(Some(older));
    assert!(hovered());
    let hovered_id = cards.hovered.unwrap();
    cards.act(hovered_id, CardKey::Close, &mut tx);
    assert_eq!(cards.cards.len(), 1);
    assert_eq!(cards.cards[0].id, newer);
    // The card under the pointer went, so the keys stop.
    assert!(cards.hovered.is_none() && !hovered());
}

#[test]
fn restore_brings_back_the_card_closed_last_but_never_a_trashed_one() {
    let file = std::env::temp_dir().join(format!("hex-card-{}.png", std::process::id()));
    std::fs::write(&file, b"png").unwrap();
    let on_disk = || {
        let mut shot = shot([800, 600]);
        shot.path = file.clone();
        shot
    };
    let mut cards = Cards::still(vec![on_disk(), on_disk()], (800.0, 600.0), None);
    let mut tx = Tx::default();
    let (first, second) = (cards.cards[0].id, cards.cards[1].id);
    assert!(!cards.restore());
    cards.close(first, &mut tx);
    cards.close(second, &mut tx);
    assert!(restorable());
    assert!(cards.restore());
    assert_eq!(cards.cards.len(), 1);
    assert!(cards.restore());
    assert_eq!(cards.cards.len(), 2);
    assert!(!cards.restore() && !restorable());

    // A trashed card is gone for good, and one whose file went is skipped.
    let id = cards.cards[1].id;
    cards.discard(id, &mut tx);
    assert!(!restorable());
    let id = cards.cards[0].id;
    cards.close(id, &mut tx);
    std::fs::remove_file(&file).unwrap();
    assert!(!cards.restore());
}

#[test]
fn snappier_thumbnail_and_flight_timings_stay_critically_damped() {
    const {
        assert!(flight::FLY.duration <= 0.35 && flight::FLY.bounce == 0.0);
        assert!(flight::LIFT.duration < flight::FLY.duration && flight::LIFT.bounce == 0.0);
        assert!(FADE.duration <= 0.16 && LEAVE.duration <= 0.18 && LEAVE_S <= 0.30);
    }
    assert_eq!(
        REDUCED,
        crate::rune_ui::capture_capsule::tuning::spring(crate::rune_hud::spring::REDUCED_FADE)
    );
}

#[test]
#[cfg(not(target_os = "windows"))]
fn opening_a_recording_uses_the_default_player() {
    let path = std::path::Path::new("/tmp/clip.mov");
    let cmd = files::open_in_player_command(path);
    let args: Vec<String> = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    #[cfg(target_os = "macos")]
    assert_eq!(cmd.get_program(), "/usr/bin/open");
    #[cfg(not(target_os = "macos"))]
    assert_eq!(cmd.get_program(), "xdg-open");
    assert_eq!(args, vec!["/tmp/clip.mov".to_owned()]);
}

#[test]
fn card_drag_out_allows_in_app_drops_onto_the_editor() {
    let cards = Cards::one(shot([800, 600]), false);
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        PREVIEW,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);
    assert!(
        rt.elements()
            .into_iter()
            .any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("card-"))),
        "a rendered card"
    );

    #[cfg(target_os = "macos")]
    {
        let cmd = files::open_in_preview_command(std::path::Path::new("/tmp/shot.png"));
        assert_eq!(cmd.get_program(), "/usr/bin/open");
    }
}

#[test]
fn a_shot_holds_where_it_was_taken_until_drawn_then_flies_to_its_slot() {
    let mut cards = Cards::still(Vec::new(), (1440.0, 900.0), None);
    let mut tx = Tx::default();
    let taken = [270.0, 150.0, 900.0, 600.0];
    let id = cards.push(shot([1800, 1200]), Some(taken), None);
    let slot = cards.slots()[0].1;
    let rect = |cards: &Cards| cards.get(id).unwrap().flight.rect();

    // The panel is still coming up: however long it takes, the card is the
    // shot itself, flat on the screen it was part of.
    let mut now = 10.0;
    for _ in 0..40 {
        step(&mut cards, now, &mut tx, false);
        now += 1.0 / 120.0;
    }
    assert_eq!(rect(&cards), taken, "it left before anyone saw it");
    assert_eq!(cards.get(id).unwrap().flight.lift(), 0.0);

    // Drawn there: one beat, then it lifts off and lands in its slot.
    cards.get(id).unwrap().drawn.set(true);
    step(&mut cards, now, &mut tx, false);
    assert_eq!(rect(&cards), taken, "the beat it's seen where it was taken");
    now += shutter::HOLD_S;
    let mut frames = 0;
    while rect(&cards) != slot {
        step(&mut cards, now, &mut tx, false);
        now += 1.0 / 120.0;
        frames += 1;
        assert!(frames < 120, "it never landed: {:?}", rect(&cards));
    }
    assert!(frames > 20, "a flight, not a jump: {frames} frames");
    assert_eq!(cards.get(id).unwrap().flight.lift(), 1.0);

    // Reduce Motion never holds or flies: it's in its slot at once.
    let mut still = Cards::still(Vec::new(), (1440.0, 900.0), None);
    still.reduced.set(true);
    let id = still.push(shot([1800, 1200]), Some(taken), None);
    step(&mut still, 0.0, &mut tx, false);
    assert_eq!(still.get(id).unwrap().flight.rect(), still.slots()[0].1);
}

#[test]
fn the_shutter_flashes_what_was_shot_and_keeps_the_overlay_for_its_card() {
    let mut cards = Cards::still(Vec::new(), (1440.0, 900.0), None);
    let mut tx = Tx::default();
    let taken = [270.0, 150.0, 900.0, 600.0];
    cards.flash = Some(shutter::Flash::over(taken, cards.screen));
    step(&mut cards, 0.0, &mut tx, false);
    assert!(cards.flash.is_some() && cards.leaving.is_none());
    cards.flash.as_ref().unwrap().see();
    // It fades in under a quarter of a second, and the empty overlay waits
    // on for the card rather than hiding under it.
    let mut now = 0.0;
    while cards
        .flash
        .as_ref()
        .is_some_and(|flash| flash.level() > 0.0)
    {
        now += 1.0 / 120.0;
        step(&mut cards, now, &mut tx, false);
        assert!(now < 0.25, "still flashing at {now}");
    }
    step(&mut cards, now + LEAVE_S, &mut tx, false);
    assert!(cards.flash.is_some() && cards.leaving.is_none());
    // The card lands on the stack: the flash is done with.
    cards.push(shot([1800, 1200]), Some(taken), None);
    step(&mut cards, now + LEAVE_S + 0.01, &mut tx, false);
    assert!(cards.flash.is_none());

    // Reduce Motion: no flash at all.
    let mut still = Cards::still(Vec::new(), (1440.0, 900.0), None);
    still.reduced.set(true);
    still.flash = Some(shutter::Flash::over(taken, still.screen));
    step(&mut still, 0.0, &mut tx, false);
    assert!(still.flash.is_none());
}

#[test]
fn only_the_dragged_file_is_protected_from_auto_close_until_its_drag_ends() {
    let mut cards = Cards::still(vec![shot([80, 50]), shot([60, 40])], STACK_SCREEN, None);
    let (older, newer) = (cards.cards[0].id, cards.cards[1].id);
    let mut tx = Tx::default();
    cards.drag_began(newer, &mut tx);
    cards.drag_ended(older, &mut tx);
    assert_eq!(cards.file_drag, Some(newer));
    step(&mut cards, 0.0, &mut tx, true);
    step(&mut cards, AUTO_CLOSE_S, &mut tx, true);
    assert!(cards.get(older).is_none());
    assert!(cards.get(newer).is_some());
    cards.drag_ended(newer, &mut tx);
    assert_eq!(cards.file_drag, None);
    assert!(!cards.busy(newer));
    assert!(cards.deletion.is_none());
    assert!(cards.get(newer).is_some());
}

#[test]
fn dragging_a_file_keeps_card_labels_and_hides_delete_until_release() {
    fn walk<'a>(node: &'a rune::rune_json::Value, out: &mut Vec<&'a rune::rune_json::Value>) {
        out.push(node);
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, out);
        }
    }

    let mut cards = stack();
    let (id0, id1, id2) = (cards.cards[0].id, cards.cards[1].id, cards.cards[2].id);
    cards.hover(Some(id2));
    let screen = cards.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        screen,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);

    let delete = format!("card-{id2}-delete");
    assert!(rt.presented(&delete).is_some());
    let (card, _) = rt.presented(&format!("card-{id2}")).unwrap();
    let (copy, _) = rt.presented(&format!("card-{id2}-copy")).unwrap();
    let (edit, _) = rt.presented(&format!("card-{id2}-edit")).unwrap();
    assert_eq!((copy[3], edit[3]), (44., 44.));
    assert_eq!(copy[1], edit[1]);
    assert_eq!(copy[1] + copy[3] * 0.5, card[1] + card[3] * 0.5);
    assert_eq!((copy[2], edit[2]), (92., 44.));
    assert!(copy[0] + copy[2] <= edit[0]);
    assert_eq!((edit[0] + 6.) - (copy[0] + copy[2]), 8.);
    rt.update(|s, tx| s.drag_began(id2, tx));
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.state.file_drag, Some(id2));
    assert!(rt.presented(&delete).is_none());
    let tree = rt.accessibility_json();
    let mut nodes = Vec::new();
    walk(&tree, &mut nodes);
    let find = |key: &str| {
        nodes
            .iter()
            .find(|n| n["key"].as_str() == Some(key))
            .copied()
            .unwrap_or_else(|| panic!("missing key {key} in a11y tree: {tree}"))
    };

    let c0 = find(&format!("card-{id0}"));
    assert_eq!(c0["role"].as_str(), Some("button"));
    assert_eq!(c0["name"].as_str(), Some("Screenshot"));

    let c1 = find(&format!("card-{id1}"));
    assert_eq!(c1["role"].as_str(), Some("button"));
    assert_eq!(
        c1["name"].as_str(),
        Some("Recording, 0:13, audio track present, 12 MB")
    );

    let c2 = find(&format!("card-{id2}"));
    assert_eq!(c2["role"].as_str(), Some("button"));
    assert_eq!(
        c2["name"].as_str(),
        Some("Recording, 0:15, no audio track, 867 KB")
    );
    rt.update(|s, tx| {
        s.drag_ended(id2, tx);
        s.hover(Some(id2));
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.presented(&delete).is_some());
    assert!(rt.state.deletion.is_none());
}

#[test]
fn flying_cards_do_not_intercept_clicks_or_hover_until_resting_and_waiting_flash_is_idle() {
    let mut cards = Cards {
        screen: PREVIEW,
        ..Cards::default()
    };
    let taken = [20.0, 20.0, 320.0, 220.0];
    let crisp = shot([1600, 1200]).image;
    let id = cards.push(shot([800, 600]), Some(taken), Some(crisp));
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        PREVIEW,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);

    // While still flying in across the display, moving or clicking over the card
    // neither sets `hovered` nor lends the card to the editor.
    rt.pointer_move(100.0, 100.0);
    rt.pointer_down(100.0, 100.0);
    rt.pointer_up(100.0, 100.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hovered, None);
    assert_eq!(rt.state.get(id).unwrap().lent, Lent::No);
    rt.update(|s, tx| {
        step(s, 0.0, tx, false);
    });
    assert!(
        rt.state.get(id).unwrap().sharp.is_some(),
        "sharp image must stay retained until the card actually lands in its slot"
    );

    // Once landed in its corner slot, hovering sets `hovered = Some(id)`.
    rt.update(|s, _| s.land());
    rt.frame(0.0);
    let (slot, _) = rt.presented(&format!("card-{id}")).expect("landed card");
    rt.pointer_move(slot[0] + slot[2] * 0.5, slot[1] + slot[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hovered, Some(id));

    // A flash waiting unseen or waiting after fade for its card returns `changed == false`.
    let mut flash_cards = Cards::still(Vec::new(), (1440.0, 900.0), None);
    flash_cards.flash = Some(shutter::Flash::over(
        [0.0, 0.0, 200.0, 150.0],
        (1440.0, 900.0),
    ));
    let mut tx = Tx::default();
    assert!(
        !step(&mut flash_cards, 0.0, &mut tx, false),
        "unseen flash waiting for first draw does not mark state changed"
    );
}

#[test]
fn a_landed_recording_still_opens_on_its_sharp_first_frame() {
    // Tall enough for two cards.
    let mut cards = Cards {
        screen: (1440.0, 900.0),
        ..Cards::default()
    };
    let taken = Some([20.0, 20.0, 320.0, 220.0]);
    let crisp = || Some(shot([1600, 1200]).image);
    let still = cards.push(shot([800, 600]), taken, crisp());
    let movie = cards.push(recording(shot([800, 600])), taken, crisp());
    let opens_on = |cards: &Cards, id| cards.get(id).unwrap().opens_on().pixels().size();
    assert_eq!(opens_on(&cards, still), (1600, 1200));
    assert_eq!(opens_on(&cards, movie), (1600, 1200));

    cards.land();
    // A shot's editor reads its PNG at once; a recording's takes a second
    // to read the movie, and must not show the thumbnail until then.
    assert_eq!(opens_on(&cards, still), (800, 600));
    assert_eq!(opens_on(&cards, movie), (1600, 1200));
    assert!(
        cards.get(movie).unwrap().sharp.is_none(),
        "the card draws small"
    );

    // Closed, it keeps only its thumbnail.
    cards.retire(movie);
    assert!(cards.closed.last().unwrap().poster.is_none());
}

#[test]
fn landing_frame_without_sharp_marks_changed_so_card_becomes_closable() {
    // Regression: when a card without a `sharp` image (small shot, restored card,
    // or an older card pushed up a slot when another screenshot arrives) finishes
    // its flight, Flight::step() lands it and returns false. step() must still
    // return true on that landing frame so card::view() rebuilds with .hit() and
    // the Close button attached instead of staying stuck non-interactive forever.
    let mut cards = Cards {
        screen: PREVIEW,
        ..Cards::default()
    };
    let id = cards.push(shot([300, 200]), Some([20.0, 20.0, 200.0, 140.0]), None);
    cards.cards[0].drawn.set(true);

    let mut tx = Tx::default();
    let mut now = 0.0;
    let mut landed_changed = None;
    for _ in 0..240 {
        let was_resting = cards.get(id).unwrap().flight.resting();
        let changed = step(&mut cards, now, &mut tx, false);
        let is_resting = cards.get(id).unwrap().flight.resting();
        if !was_resting && is_resting {
            landed_changed = Some(changed);
            break;
        }
        now += 1.0 / 60.0;
    }
    assert_eq!(
        landed_changed,
        Some(true),
        "landing frame must return changed=true so Rune rebuilds card::view() with .hit() and Close"
    );

    // Once settled, subsequent idle polls must return false (no 120 FPS idle spin).
    now += 1.0 / 60.0;
    assert!(
        !step(&mut cards, now, &mut tx, false),
        "settled card should stay idle after landing frame"
    );
}

#[test]
fn recording_badge_centers_at_bottom_and_hides_while_active() {
    let cards = Cards::one(recording(desktop([1280, 720], 2)), false);
    let id = cards.cards[0].id;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        PREVIEW,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);

    let card_key = format!("card-{id}");
    let badge_key = format!("card-{id}-badge");
    let pill_key = format!("card-{id}-badge-pill");
    let (card, _) = rt.presented(&card_key).expect("resting recording card");
    let (badge, opacity) = rt.presented(&badge_key).expect("recording facts badge");
    assert_eq!(opacity, 1.0, "resting recording shows its facts badge");
    assert_eq!(
        badge,
        [card[0], card[1] + card[3] - 28.0, card[2], 18.0],
        "the badge row spans the bottom of the card"
    );
    let (pill, _) = rt.presented(&pill_key).expect("recording facts pill");
    assert!(
        (pill[0] + pill[2] * 0.5 - (card[0] + card[2] * 0.5)).abs() < 0.01,
        "facts pill centered on the card: pill={pill:?} card={card:?}"
    );
    assert!(
        (pill[1] + pill[3] - (card[1] + card[3] - 10.0)).abs() < 0.01,
        "facts pill bottom is flush with the corner faces: pill={pill:?} card={card:?}"
    );
    assert!(pill[2] <= 120.0, "facts pill stays narrow: {}", pill[2]);

    rt.update(|s, _| s.hover(Some(id)));
    rt.settle_all();
    rt.frame(0.0);
    let (_, opacity) = rt
        .presented(&badge_key)
        .expect("badge stays mounted at zero opacity");
    assert_eq!(opacity, 0.0, "hovering fades the badge away");

    rt.update(|s, tx| s.drag_began(id, tx));
    rt.settle_all();
    rt.frame(0.0);
    let (_, opacity) = rt.presented(&badge_key).expect("badge during drag");
    assert_eq!(opacity, 1.0, "dragging brings the badge back");

    rt.update(|s, tx| {
        s.drag_ended(id, tx);
        s.hover(None);
    });
    rt.settle_all();
    rt.frame(0.0);
    let (_, opacity) = rt.presented(&badge_key).expect("badge after drag");
    assert_eq!(opacity, 1.0, "the badge stays after the pointer leaves");
}

#[test]
fn idle_recording_note_clears_the_bottom_badge() {
    let mut cards = Cards::one(recording(desktop([1280, 720], 2)), false);
    let id = cards.cards[0].id;
    cards.note(id, "Couldn't copy".into(), &mut Tx::default());
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        PREVIEW,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);

    let (card, _) = rt
        .presented(&format!("card-{id}"))
        .expect("resting recording card");
    let (note, _) = rt.presented("note").expect("copy failure note");
    let (pill, _) = rt
        .presented(&format!("card-{id}-badge-pill"))
        .expect("recording facts pill");
    assert_eq!(note[1], card[1] + 8.0, "resting note sits at the top inset");
    assert!(
        note[1] + note[3] <= pill[1],
        "note {note:?} must clear the bottom badge {pill:?}"
    );
}
