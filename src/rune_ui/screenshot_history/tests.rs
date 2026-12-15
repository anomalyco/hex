use super::*;

// The fake reader publishes complete snapshots, just like the worker. No
// screen, live settings, clipboard, or user history is needed.
fn listing(ids: &[u64]) -> Listing {
    Listing::Ready(
        ids.iter()
            .map(|&id| Shot {
                id,
                at_ms: 1_795_262_400_000 + id,
                original: format!("{id}.png").into(),
                thumbnail: format!("{id}-preview.png").into(),
            })
            .collect(),
    )
}

fn panel(ids: &[u64]) -> Panel {
    let mut s = Panel {
        open: true,
        size: SIZE,
        ..Panel::default()
    };
    s.replace(0, listing(ids));
    s
}

fn press(s: &mut Panel, key: Key) -> bool {
    on_key(
        s,
        &KeyEvent {
            key,
            mods: Mods::NONE,
        },
        &mut Tx::default(),
    )
}

#[test]
fn newest_first_arrows_stop_at_edges_and_return_opens_only_markup() {
    let mut s = panel(&[3, 2, 1]);
    let (send, receive) = sync_channel(1);
    s.actions = Some(send);
    assert_eq!(s.selected().unwrap().id, 3);
    for key in [Key::Up, Key::Right, Key::Down, Key::Down, Key::Left] {
        assert!(press(&mut s, key));
    }
    assert_eq!(s.selected().unwrap().id, 2);
    assert!(press(&mut s, Key::Enter));
    assert!(matches!(receive.try_recv(), Ok((2, Action::Annotate))));
    assert!(!press(&mut s, Key::Enter));
    assert!(receive.try_recv().is_err());
}

#[test]
fn expiry_never_transfers_confirmation_to_another_shot() {
    let mut s = panel(&[3, 2, 1]);
    s.step(1);
    s.confirm = true;
    s.replace(0, listing(&[4, 3, 2, 1]));
    assert_eq!(s.cursor, 2);
    assert!(s.confirm);
    s.replace(0, listing(&[4, 3]));
    assert_eq!(s.selected().unwrap().id, 3);
    assert!(!s.confirm);
    let (send, receive) = sync_channel(1);
    s.actions = Some(send);
    s.dispatch(Action::Remove);
    assert!(receive.try_recv().is_err());
    s.confirm = true;
    s.dispatch(Action::Remove);
    assert!(matches!(receive.try_recv(), Ok((3, Action::Remove))));
}

#[test]
fn escape_invalidates_late_snapshots_and_reopen_starts_at_the_top() {
    let mut s = panel(&[3, 2, 1]);
    s.step(2);
    assert!(press(&mut s, Key::Escape));
    assert!(!s.open);
    assert!(s.selected().is_none());
    s.open = true;
    assert!(!s.replace(0, listing(&[3, 2, 1])));
    assert!(s.replace(1, listing(&[5, 4, 3])));
    assert_eq!(s.selected().unwrap().id, 5);
}

#[test]
fn disabled_empty_and_failed_snapshots_drop_private_images_and_actions() {
    for state in [Listing::Disabled, Listing::Failed, listing(&[])] {
        let mut s = panel(&[1]);
        let cache = ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.rgba(1, 1, vec![255; 4]);
        s.thumbs.get_mut().push_back((1, image.clone()));
        s.preview = Some(image);
        s.replace(0, state);
        assert!(s.thumbs.get_mut().is_empty());
        assert!(s.preview.is_none());
        assert!(!press(&mut s, Key::Enter));
    }
}

#[test]
fn centered_on_negative_origin_and_within_a_small_visible_frame() {
    let (w, h, placement) = frame([-1280., -100., 1280., 800.]);
    assert_eq!((w, h), SIZE);
    assert_eq!(
        placement,
        OverlayPlacement::Rect {
            x: -1080.,
            y: 20.,
            width: w,
            height: h
        }
    );
    let (w, h, _) = frame([0., 24., 640., 456.]);
    assert!(w < 640. && h < 456.);
}

#[test]
fn both_themes_build_a_virtual_list_and_named_actions() {
    for system_dark in [false, true] {
        let ids = (1..=500).rev().collect::<Vec<_>>();
        let env = rune::Env {
            system_dark,
            scale: 1.,
        };
        let text =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = crate::rune_ui::offscreen::runtime(panel(&ids), view::panel, SIZE, env, text);
        for _ in 0..4 {
            rt.settle_all();
            rt.frame(1. / 60.);
        }
        for key in [
            RAIL,
            "history-shot-500",
            "history-close",
            "history-copy",
            "history-more",
            "history-annotate",
        ] {
            assert!(rt.find(key).is_some(), "{key}");
        }
        assert!(rt.find("history-shot-1").is_none());
    }
}

/// Opt-in review renders only. No installed overlay, archive reader, settings,
/// capture permissions, or golden comparison.
#[test]
fn screenshot_history_snapshots() {
    use crate::rune_ui::offscreen;
    use rune::render::{Gpu, write_png};

    let Some(dir) = std::env::var_os("HEX_SCREENSHOT_HISTORY_SNAPS").filter(|v| !v.is_empty())
    else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gpu = Gpu::try_new(Gpu::instance(), None).expect("history snapshots need a GPU adapter");
    let scale = 2.;
    let (w, h) = ((SIZE.0 * scale) as u32, (SIZE.1 * scale) as u32);
    for system_dark in [false, true] {
        let theme = if system_dark { "dark" } else { "light" };
        for (state, fixture) in [("populated", populated()), ("empty", panel(&[]))] {
            let env = rune::Env { system_dark, scale };
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let mut rt = offscreen::runtime(fixture, view::panel, SIZE, env, text);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            assert!(rt.find("history-close").is_some());
            assert_eq!(rt.find("history-copy").is_some(), state == "populated");
            let name = format!("screenshot-history-{state}-{theme}.png");
            write_png(&dir.join(name), w, h, &pixels).unwrap();
        }
    }
}

fn populated() -> Panel {
    // Resolve a local wall time so the displayed labels agree across time zones.
    let newest = crate::meeting::query::parse_time("2026-11-18T15:42", 0, false).unwrap();
    let cache = ImageCache::new(std::sync::Arc::new(|| {}));
    let mut s = panel(&[]);
    let mut rows = Vec::new();
    for i in 0..12_u32 {
        let id = u64::from(12 - i);
        rows.push(Shot {
            id,
            at_ms: newest - u64::from(i) * 47 * 60_000,
            original: PathBuf::new(),
            thumbnail: PathBuf::new(),
        });
        s.thumbs
            .get_mut()
            .push_back((id, synthetic(&cache, i, 160, 100)));
    }
    // Install the images directly: selecting via the live path requests a
    // file decode. All twelve rows fit in the thumbnail cache.
    s.listing = Listing::Ready(rows);
    s.preview = Some(synthetic(&cache, 0, 1280, 800));
    s.images = Some(cache);
    s
}

/// A synthetic desktop with a plotted series. Use the same coordinates for
/// preview and thumbnail, varying the backdrop and curve between captures.
fn synthetic(cache: &ImageCache, index: u32, w: u32, h: u32) -> Image {
    let colors = [
        [42_u8, 96, 164],
        [33, 125, 105],
        [154, 84, 70],
        [95, 81, 153],
    ];
    let [r, g, b] = colors[index as usize % colors.len()];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x * 160 / w, y * 100 / h);
            let tint = ((u + v) / 5) as u8;
            let curve = 65 - u / 5 + (u + 7 * index).abs_diff(87) % 24 / 2;
            let rgb = match (u, v) {
                (20..140, 12..20) => [226, 230, 235],
                (20..44, 20..88) => [236, 239, 242],
                (51..82, 27..31) => [57, 65, 78],
                (51..109, 34..36) => [194, 201, 209],
                (51..133, 40..80) if v.abs_diff(curve) <= 1 => [r, g, b],
                (51..133, 40..80) if v > curve => [215, 231, 240],
                (20..140, 20..88) => [252, 252, 253],
                _ => [r + tint, g + tint, b + tint],
            };
            rgba.extend(rgb);
            rgba.push(255);
        }
    }
    let image = cache.rgba(w, h, rgba);
    assert_eq!(image.wait().unwrap(), [w, h]);
    image
}
