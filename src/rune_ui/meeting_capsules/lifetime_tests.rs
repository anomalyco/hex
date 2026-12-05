use super::*;

fn recording() -> Kind {
    Kind::Recording(Recording {
        id: "fixture".into(),
        title: "Meeting".into(),
        started: Instant::now(),
        automatic: false,
        warning: None,
    })
}

#[test]
fn overlay_profile_waveform_view_rebuilds() {
    thread_local! {
        static VIEWS: Cell<usize> = const { Cell::new(0) };
        static BASELINE: Cell<bool> = const { Cell::new(false) };
        static START: Cell<Instant> = Cell::new(Instant::now());
    }
    fn counted(c: &Capsule, cx: &mut Cx<Capsule>) -> El {
        VIEWS.set(VIEWS.get() + 1);
        view(c, cx)
    }
    let measure = |baseline| {
        BASELINE.set(baseline);
        let start = Instant::now();
        START.set(start);
        let (original, _, _) = tests::runtime(recording(), false, true, RECORDING_WINDOW);
        let mut rt = crate::rune_ui::offscreen::runtime(
            original.state,
            counted,
            RECORDING_WINDOW,
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.state.waveform = Some(Box::new(waveform::Listening::new(start)));
        rt.poll = Some(|c, time, tx| {
            let at = START.get() + Duration::from_secs_f64(time);
            if BASELINE.get() {
                waveform::feed(c, at, || [0.1, 0.0]).unwrap().0
            } else {
                waveform::poll_at(c, at, || [0.1, 0.0], tx)
            }
        });
        for frame in 0..=60 {
            rt.frame(f64::from(frame) / 60.0);
        }
        VIEWS.set(0);
        for frame in 61..=120 {
            rt.frame(f64::from(frame) / 60.0);
        }
        VIEWS.get()
    };
    let before = measure(true);
    let after = measure(false);
    eprintln!("METRIC overlay.waveform_views_per_second baseline={before} compositor={after}");
    assert_eq!((before, after), (60, 0));
}

#[test]
fn copied_feedback_expires_without_an_external_tick() {
    let (mut rt, _, _) = tests::runtime(recording(), false, true, RECORDING_WINDOW);
    let start = Instant::now();
    rt.state.live.copied = Some((LiveCopy::Prompt, start));
    rt.update(|c, tx| {
        assert!(!c.poll_deadlines(start + COPIED_FEEDBACK / 2, tx));
        assert!(c.poll_deadlines(start + COPIED_FEEDBACK, tx));
        assert!(c.live.copied.is_none());
    });
}

#[test]
fn a_hidden_capsule_releases_its_transcript_and_field() {
    let (mut rt, _, _) = tests::runtime(recording(), false, true, RECORDING_WINDOW);
    rt.state.live.entries = tests::call();
    rt.state.waveform = Some(Box::new(waveform::Listening::new(Instant::now())));
    rt.update(|c, tx| c.dismiss(tx));
    for frame in 1..=120 {
        rt.frame(f64::from(frame) / 60.0);
    }
    assert!(rt.state.live.entries.is_empty());
    assert!(rt.state.waveform.is_none());
}
