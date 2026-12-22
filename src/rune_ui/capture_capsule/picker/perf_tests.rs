//! CPU-only overlay probes: no native window, GPU, microphone or screen capture.
use std::hint::black_box;
use std::time::Instant;

use super::super::surface;
use super::unified::Purpose;
use super::unified_tests::{sample_bar, unified_state};
use super::{Mode, tests};

fn report(name: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "METRIC {name}_us p50={:.3} p10={:.3} p90={:.3} max={:.3}",
        samples[4], samples[0], samples[7], samples[8]
    );
}

#[test]
fn overlay_profile_first_layout_and_pointer_frames() {
    use rune::text::TextSystem;
    let mut opens = Vec::new();
    let mut frames = Vec::new();
    for run in 0..10 {
        let mut aim = tests::aim(Mode::Area, [200.0, 200.0]);
        aim.display = [0.0, 0.0, 2560.0, 1440.0];
        let mut state = unified_state(aim, sample_bar(Purpose::Shot, true));
        state.backdrop = false;
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let start = Instant::now();
        let mut rt = crate::rune_ui::offscreen::runtime(
            state,
            super::view,
            (2560.0, 1440.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
            text,
        );
        rt.frame(0.0);
        let open = start.elapsed().as_secs_f64() * 1e6;
        rt.settle_all();
        let start = Instant::now();
        for i in 0..120 {
            rt.update(|s, tx| s.moved([200.0 + i as f32, 200.0], tx));
            rt.frame(1.0 / 120.0);
        }
        if run != 0 {
            opens.push(open);
            frames.push(start.elapsed().as_secs_f64() * 1e6 / 120.0);
        }
    }
    report("overlay.first_layout", opens);
    report("overlay.pointer_frame", frames);
}

#[test]
fn overlay_profile_area_drag_frames() {
    use rune::text::TextSystem;
    let mut frames = Vec::new();
    let mut measurements = 0;
    for run in 0..10 {
        let mut aim = tests::aim(Mode::Area, [200.0, 200.0]);
        aim.display = [0.0, 0.0, 2560.0, 1440.0];
        let mut state = unified_state(aim, sample_bar(Purpose::Shot, true));
        state.backdrop = false;
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = crate::rune_ui::offscreen::runtime(
            state,
            super::view,
            (2560.0, 1440.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
            text,
        );
        rt.frame(0.0);
        rt.settle_all();
        rt.update(|s, tx| s.dragged(rune::Phase::Down, [200.0, 200.0], false, tx));
        rt.frame(1.0 / 120.0);
        surface::take_measurements();
        let start = Instant::now();
        for i in 0..120 {
            let at = [200.0 + i as f32, 200.0 + i as f32];
            rt.update(|s, tx| {
                s.moved(at, tx);
                s.dragged(rune::Phase::Move, at, false, tx);
            });
            rt.frame(1.0 / 120.0);
            if run == 0 {
                measurements += surface::take_measurements();
            }
        }
        if run != 0 {
            frames.push(start.elapsed().as_secs_f64() * 1e6 / 120.0);
        } else {
            surface::take_measurements();
        }
    }
    report("overlay.area_drag_frame", frames);
    assert!(
        measurements <= 4,
        "area drag must reuse tabular measurements: {measurements}"
    );

    let mut aim = tests::aim(Mode::Area, [5.0, 5.0]);
    aim.display = [0.0, 0.0, 2560.0, 1440.0];
    let mut bar = sample_bar(Purpose::Shot, true);
    bar.controls.cursor_info = true;
    let mut state = unified_state(aim, bar);
    state.backdrop = false;
    let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut rt = crate::rune_ui::offscreen::runtime(
        state,
        super::view,
        (2560.0, 1440.0),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        text,
    );
    rt.frame(0.0);
    rt.settle_all();
    surface::take_measurements();
    let mut cursor_measurements = 0;
    for i in 0..120 {
        let at = [5.0 + i as f32, 5.0];
        rt.update(|s, tx| s.moved(at, tx));
        rt.frame(1.0 / 120.0);
        cursor_measurements += surface::take_measurements();
    }
    eprintln!("METRIC overlay.cursor_info_measurements={cursor_measurements}");
    assert!(
        cursor_measurements <= 4,
        "cursor readout must reuse tabular measurements: {cursor_measurements}"
    );
}

/// Deliberate, metadata-only OS probes. Never opens a device or captures pixels.
#[test]
#[ignore = "on-demand native API timing; needs a macOS desktop session"]
fn overlay_profile_native_queries() {
    for (name, query) in [
        (
            "overlay.pointer_display",
            (|| usize::from(super::pointer_display().is_some())) as fn() -> usize,
        ),
        (
            "overlay.window_list",
            (|| scrawl_capture::capture::list_selectable_windows().len()) as fn() -> usize,
        ),
        (
            "overlay.microphones",
            (|| crate::audio::input_devices().map_or(0, |devices| devices.names.len()))
                as fn() -> usize,
        ),
    ] {
        if name == "overlay.window_list" && !scrawl_capture::capture::screen_capture_usable(false) {
            eprintln!("METRIC overlay.window_list skipped=screen-recording-not-granted");
            continue;
        }
        let count = query();
        eprintln!("METRIC {name}.items={count}");
        let mut samples = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            black_box(query());
            samples.push(start.elapsed().as_secs_f64() * 1e6);
        }
        report(name, samples);
    }
}

#[test]
fn overlay_profile_stationary_window_pointer_budget() {
    let mut state = unified_state(
        tests::aim(Mode::Window, [200.0, 200.0]),
        sample_bar(Purpose::Shot, true),
    );
    // A realistic long browser title exercises the same truncation as a
    // hovered window. Warm both the font and shaping caches before timing.
    state.aim.as_mut().unwrap().windows.as_mut().unwrap()[0].label =
        "Browser — a document title with a long description and many open tabs ".repeat(4);
    state.restage();
    let mut samples = Vec::new();
    let mut measurements = 0;
    for _ in 0..9 {
        surface::take_measurements();
        let start = Instant::now();
        for i in 0..120 {
            state.aim.as_mut().unwrap().pointer = Some([200.0 + (i % 100) as f32, 200.0]);
            black_box(state.restage());
        }
        samples.push(start.elapsed().as_secs_f64() * 1e6 / 120.0);
        measurements += surface::take_measurements();
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "METRIC overlay.pointer_us p50={:.3} p10={:.3} p90={:.3} max={:.3} measurements={measurements}",
        samples[4], samples[0], samples[7], samples[8]
    );
    assert_eq!(
        measurements, 0,
        "same hovered window must not remeasure its badge"
    );
}

#[test]
fn overlay_profile_bar_poll() {
    let mut state = unified_state(
        tests::aim(Mode::Area, [200.0, 200.0]),
        sample_bar(Purpose::Record, true),
    );
    let mut samples = Vec::new();
    let mut measurements = 0;
    state.dock_bar();
    for _ in 0..9 {
        surface::take_measurements();
        let start = Instant::now();
        for _ in 0..1000 {
            black_box(state.dock_bar());
        }
        samples.push(start.elapsed().as_secs_f64() * 1e6 / 1000.0);
        measurements += surface::take_measurements();
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "METRIC overlay.dock_poll_us p50={:.3} p10={:.3} p90={:.3} max={:.3} measurements={measurements}",
        samples[4], samples[0], samples[7], samples[8]
    );
    assert_eq!(
        measurements, 0,
        "an unchanged bar must not reshape its labels"
    );
}

/// Same-process A/B, alternating cache reuse and cache eviction. This isolates
/// badge-layout reuse from machine load and from the runtime's own text cache.
#[test]
#[ignore = "on-demand paired timing; the regular test gates measurement count"]
fn overlay_profile_badge_cache_comparison() {
    for (name, title) in [
        ("short", "Browser — document".to_owned()),
        (
            "long",
            "Browser — a document title with a long description and many open tabs ".repeat(4),
        ),
    ] {
        let mut state = unified_state(
            tests::aim(Mode::Window, [200.0, 200.0]),
            sample_bar(Purpose::Shot, true),
        );
        state.aim.as_mut().unwrap().windows.as_mut().unwrap()[0].label = title;
        state.restage();
        let mut cached = Vec::new();
        let mut uncached = Vec::new();
        for run in 0..10 {
            for reuse in if run % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                let start = Instant::now();
                for i in 0..120 {
                    if !reuse {
                        state.badge_layout = Default::default();
                    }
                    state.aim.as_mut().unwrap().pointer = Some([200.0 + (i % 100) as f32, 200.0]);
                    black_box(state.restage());
                }
                if run != 0 {
                    let sample = start.elapsed().as_secs_f64() * 1e6 / 120.0;
                    if reuse {
                        cached.push(sample)
                    } else {
                        uncached.push(sample)
                    }
                }
            }
        }
        report(&format!("overlay.{name}.uncached"), uncached);
        report(&format!("overlay.{name}.cached"), cached);
    }
}
