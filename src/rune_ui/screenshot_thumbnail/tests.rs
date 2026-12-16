use std::path::PathBuf;

use rune::Tx;

use super::*;

thread_local! {
    /// What the editor lent or gave back, for a test standing in for the
    /// stack's overlay.
    pub(super) static LENT: std::cell::RefCell<Vec<(u64, Lent)>> = const { std::cell::RefCell::new(Vec::new()) };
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
    let images = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = images.rgba(w, h, rgba);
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
    shot.recording = Some(Recording {
        duration_ms: 12_400,
        words: Vec::new(),
    });
    shot
}

/// Three cards on a display tall enough for them: an older window shot, a
/// recording, and the newest shot in the corner.
fn stack() -> Cards {
    Cards::still(
        vec![
            desktop([1200, 900], 1),
            recording(desktop([1440, 900], 2)),
            desktop([1440, 900], 0),
        ],
        STACK_SCREEN,
        None,
    )
}

/// The display the stack's golden rests on.
const STACK_SCREEN: (f32, f32) = (420.0, 560.0);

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

/// A card at rest, under the pointer, holding a recording's length, and
/// three stacked, against `tests/golden/screenshot-thumbnail-*.png`;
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
    for name in ["rest", "hover", "recording", "stack", "trash", "trash-over"] {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let name_theme = format!("screenshot-thumbnail-{name}-{theme}");
            let cards = match name {
                "rest" => Cards::one(desktop([1440, 900], 0), false),
                "hover" => Cards::one(desktop([1440, 900], 0), true),
                "recording" => Cards::one(recording(desktop([1440, 900], 0)), false),
                "trash" | "trash-over" => {
                    let mut cards = stack();
                    let id = cards.cards[2].id;
                    cards.drag_still(id, name == "trash-over");
                    cards
                }
                _ => stack(),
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
/// room, then the middle one closing (`stack/`), and a card dragged to the
/// Trash zone and dropped (`trash/`). Without the variable or a
/// GPU adapter it does nothing.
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
    // A card carried to the Trash zone, held there, and let go: the zone
    // comes in, warms as the pointer nears, grips, and takes the card
    // (`trash/`). The picture macOS drags isn't the overlay's to draw.
    frames(
        &gpu,
        &folder.join("trash"),
        TRASH_SCREEN,
        150,
        |index, rt| {
            rt.update(|s: &mut Cards, tx| {
                match index {
                    0 => {
                        trash_zone::clear();
                        let mut cards = stack();
                        cards.screen = TRASH_SCREEN;
                        cards.land();
                        *s = cards;
                    }
                    10 => {
                        let id = s.cards[2].id;
                        s.drag_began_with(id, tx, true);
                    }
                    _ => {}
                }
                let zone = s.trash.zone();
                let [x, y] = trash_zone::center(zone);
                if (10..100).contains(&index) {
                    // In from the stack over forty frames, then held.
                    let t = (index.saturating_sub(25) as f32 / 40.0).min(1.0);
                    trash_zone::track([x + 260.0 * (1.0 - t), y - 40.0 * (1.0 - t)]);
                }
                if index == 100 {
                    let path = s.cards[2].shot.path.clone();
                    if let Some((id, from)) = trash_zone::take([x, y], &path) {
                        s.swallow(id, from, tx);
                    }
                }
                step(s, index as f64 / 60.0, tx, false);
                tx.animated();
            });
        },
    );
}

/// The display the Trash sequence plays on: the stack's, with room beside
/// it for the zone and the card's way there.
const TRASH_SCREEN: (f32, f32) = (760.0, 560.0);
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
fn its_corners_nest_in_the_displays_and_match_the_capsule() {
    assert_eq!(RADIUS, SCREEN_RADIUS - INSET);
    assert_eq!(RADIUS, super::super::capture_capsule::surface::SHELL_RADIUS);
    assert_eq!(CLOSE_RADIUS + CLOSE_INSET, RADIUS);
}

#[test]
fn the_card_keeps_the_shots_shape() {
    assert_eq!(card_size(&shot([1600, 400])), (240.0, 60.0));
    assert_eq!(card_size(&shot([300, 900])), (56.0, 168.0));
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
fn cards_of_any_shape_share_the_corners_right_edge() {
    let cards = stack();
    let slots = cards.slots();
    let right = STACK_SCREEN.0 - INSET;
    for (_, [x, _, w, _]) in &slots {
        assert_eq!(x + w, right);
    }
    // Each keeps its shot's shape inside the same largest size: a 4:3 shot
    // is narrower than a 16:10 one.
    assert_eq!(slots[0].1[2..], [224.0, 168.0]);
    assert_eq!(slots[2].1[2..], [240.0, 150.0]);
}

#[test]
fn the_oldest_cards_close_once_the_stack_reaches_the_top() {
    let mut cards = Cards::still(Vec::new(), (800.0, 400.0), None);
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
fn the_trash_zone_keeps_any_languages_label_inside_it() {
    struct State {
        cards: Cards,
        label: &'static str,
    }
    fn view(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
        let p = crate::rune_ui::glass::paint(cx.system_dark(), cx.env().scale);
        rune::el()
            .size(s.cards.screen.0, s.cards.screen.1)
            .child(trash_view::view_labelled(
                p,
                &s.cards,
                cx.is_reduced_motion(),
                s.label,
            ))
    }

    for localized in [
        "Move to Trash",
        "Placer dans la corbeille",
        "In den Papierkorb legen",
        "Trasladar a la papelera",
        "Переместить в Корзину",
        "Перемістити в смітник",
        "Áthelyezés a Kukába",
    ] {
        // The zone at English's width, as narrow as it ever is: a label
        // wider than it wraps.
        let mut cards = stack();
        let id = cards.cards[2].id;
        cards.drag_still(id, false);
        let screen = cards.screen;
        let mut rt = crate::rune_ui::offscreen::runtime(
            State {
                cards,
                label: localized,
            },
            view,
            screen,
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.0);

        let (zone, _) = rt.presented("trash-zone").expect("trash-zone rect");
        let (text_rect, _) = rt.presented("trash-label").expect("trash-label rect");
        assert_eq!((zone[2], zone[3]), (trash_zone::WIDTH, trash_zone::HEIGHT));
        let max_w = trash_zone::WIDTH - 2.0 * trash_zone::PAD + 0.5;
        assert!(
            text_rect[2] <= max_w,
            "translation {localized:?} overflowed width: rect={text_rect:?}, max_w={max_w}"
        );
        assert!(
            text_rect[0] >= zone[0] + trash_zone::PAD - 0.5
                && text_rect[0] + text_rect[2] <= zone[0] + zone[2] - trash_zone::PAD + 0.5,
            "translation {localized:?} escaped horizontal bounds: label={text_rect:?}, zone={zone:?}"
        );
        assert!(
            text_rect[1] >= zone[1] && text_rect[1] + text_rect[3] <= zone[1] + zone[3],
            "translation {localized:?} escaped vertical bounds: label={text_rect:?}, zone={zone:?}"
        );
    }
}

#[test]
fn cards_and_trash_zone_expose_accessible_roles_and_labels() {
    fn walk<'a>(node: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
        out.push(node);
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, out);
        }
    }

    let mut cards = stack();
    let (id0, id1, id2) = (cards.cards[0].id, cards.cards[1].id, cards.cards[2].id);
    cards.drag_still(id2, false);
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
    assert_eq!(c1["name"].as_str(), Some("Recording · 0:13"));

    assert!(
        nodes
            .iter()
            .all(|n| n["key"].as_str() != Some(&format!("card-{id2}"))),
        "actively dragged card should be hidden from the accessibility tree while ghosted"
    );

    let zone = find("trash-zone");
    assert_eq!(zone["role"].as_str(), Some("group"));
    assert_eq!(zone["name"].as_str(), Some("Move to Trash"));
    assert!(
        nodes
            .iter()
            .all(|n| n["key"].as_str() != Some("trash-label")),
        "decorative inner label should be a11y-hidden"
    );

    // Once the drag ends, the card returns to the accessibility tree as a button.
    rt.update(|s, tx| s.drag_ended(id2, tx));
    rt.settle_all();
    rt.frame(0.0);
    let tree_after = rt.accessibility_json();
    let mut nodes_after = Vec::new();
    walk(&tree_after, &mut nodes_after);
    let c2 = nodes_after
        .iter()
        .find(|n| n["key"].as_str() == Some(&format!("card-{id2}")))
        .copied()
        .expect("card-3 restored after drag ends");
    assert_eq!(c2["role"].as_str(), Some("button"));
    assert_eq!(c2["name"].as_str(), Some("Screenshot"));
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
