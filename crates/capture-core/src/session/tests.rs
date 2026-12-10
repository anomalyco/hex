use std::sync::mpsc::Sender;

use super::*;
use crate::plan::{AudioPlan, CursorDrawing, Exclusions, MANIFEST_NAME, Plan};

/// What the fake stream saw, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Call {
    Detach,
    RemoveHandlers,
    OutputFinished,
    JoinOutput,
    Stop,
    Exclude(Vec<u32>),
}

#[derive(Clone, Copy)]
enum Outcome {
    Finish,
    Fail,
    Silent,
}

struct FakeStream {
    calls: Arc<Mutex<Vec<Call>>>,
    events: Sender<RecordingEvent>,
    /// How long the output takes to report after it is removed.
    finish_after: Duration,
    /// How long removing the output blocks, as `ScreenCaptureKit`'s removal waits for the file.
    detach_blocks: Duration,
    detach_fails: bool,
    outcome: Outcome,
    stop_hangs: bool,
    exclude_fails: bool,
}

impl FakeStream {
    fn log(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl SourceStream for FakeStream {
    fn detach_output(&self) -> Result<(), String> {
        self.log(Call::Detach);
        if self.detach_fails {
            return Err("detach refused".into());
        }
        let calls = Arc::clone(&self.calls);
        let events = self.events.clone();
        let finish_after = self.finish_after;
        let outcome = self.outcome;
        thread::spawn(move || {
            thread::sleep(finish_after);
            let event = match outcome {
                Outcome::Finish => RecordingEvent::Finished,
                Outcome::Fail => RecordingEvent::Failed("encoder failed".into()),
                Outcome::Silent => return,
            };
            calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Call::OutputFinished);
            let _ = events.send(event);
        });
        thread::sleep(self.detach_blocks);
        Ok(())
    }

    fn join_output(&mut self, _deadline: Instant) {
        self.log(Call::JoinOutput);
    }

    fn remove_handlers(&mut self) -> Result<(), String> {
        self.log(Call::RemoveHandlers);
        Ok(())
    }

    fn stopper(&self) -> Stopper {
        let calls = Arc::clone(&self.calls);
        let hangs = self.stop_hangs;
        Box::new(move || {
            calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Call::Stop);
            if hangs {
                thread::sleep(Duration::from_secs(2));
            }
            Ok(())
        })
    }

    fn recorded_duration(&self) -> Option<MediaTime> {
        None
    }

    fn exclude(&self, exclude: &Exclusions) -> Result<(), Error> {
        self.log(Call::Exclude(exclude.windows.clone()));
        if self.exclude_fails {
            return Err(Error::Exclusion("the display is gone".into()));
        }
        Ok(())
    }
}

struct Fixture {
    _dir: crate::test_dir::TempDir,
    active: Active,
    calls: Arc<Mutex<Vec<Call>>>,
    events: Sender<RecordingEvent>,
}

fn fixture(configure: impl FnOnce(&mut FakeStream)) -> Fixture {
    let dir = crate::test_dir::tempdir().unwrap();
    let names = Names {
        videos: vec!["recording.mp4".into()],
        ..Names::default()
    };
    fs::write(dir.path().join("recording.mp4"), b"not a movie").unwrap();
    let anchor = HostTime::now();
    let mut active = Active::new(dir.path().to_path_buf(), names, anchor);
    active.timeouts = Timeouts {
        callback: Duration::from_secs(2),
        stream_stop: Duration::from_millis(100),
    };
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (sender, receiver) = mpsc::channel();
    let mut stream = FakeStream {
        calls: Arc::clone(&calls),
        events: sender.clone(),
        finish_after: Duration::from_millis(80),
        detach_blocks: Duration::ZERO,
        detach_fails: false,
        outcome: Outcome::Finish,
        stop_hangs: false,
        exclude_fails: false,
    };
    configure(&mut stream);
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    active.sources.push(SourceRun {
        source: Source::Display(1),
        label: None,
        name: "recording.mp4".into(),
        path: dir.path().join("recording.mp4"),
        stream: Box::new(stream),
        events: RecordingEvents::new(receiver),
        first_frame: Arc::new(Mutex::new(FirstFrame::default())),
        attached: anchor,
        width: 200,
        height: 200,
        scale: Some(2.0),
        rect,
        audio_tracks: Vec::new(),
    });
    Fixture {
        _dir: dir,
        active,
        calls,
        events: sender,
    }
}

fn recording(active: Active) -> Recording {
    Recording {
        active: Some(active),
    }
}

fn calls(fixture: &Arc<Mutex<Vec<Call>>>) -> Vec<Call> {
    fixture
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[test]
fn stop_returns_at_once_while_the_output_finishes() {
    let fixture = fixture(|stream| {
        stream.detach_blocks = Duration::from_millis(200);
        stream.finish_after = Duration::from_millis(300);
    });
    let recording = recording(fixture.active);

    let started = Instant::now();
    let finishing = recording.stop();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(10), "stop took {elapsed:?}");
    assert!(!finishing.is_finished());

    let finished = finishing.wait().unwrap();
    assert_eq!(finished.error(), None);
    assert_eq!(finished.manifest.sources.len(), 1);
    let manifest = Manifest::read(&finished.dir).unwrap();
    assert_eq!(manifest.clock, Clock::MachHostNs);
    assert!(manifest.anchor_ns <= HostTime::now().as_nanos());
    assert_eq!(
        manifest.sources[0].start_ns, manifest.anchor_ns,
        "with no frame, a source starts where its output was attached"
    );
}

#[test]
fn the_stream_keeps_running_until_the_detached_output_finishes() {
    let fixture = fixture(|_| {});
    let calls_log = Arc::clone(&fixture.calls);
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert_eq!(finished.error(), None);
    assert_eq!(
        calls(&calls_log),
        [
            Call::Detach,
            Call::RemoveHandlers,
            Call::OutputFinished,
            Call::JoinOutput,
            Call::Stop
        ]
    );
}

#[test]
fn join_output_still_runs_when_detach_fails() {
    let fixture = fixture(|stream| stream.detach_fails = true);
    let calls_log = Arc::clone(&fixture.calls);
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert_eq!(finished.error(), Some("recording failed: detach refused"));
    assert!(calls(&calls_log).contains(&Call::JoinOutput));
    assert!(calls(&calls_log).contains(&Call::Stop));
}

#[test]
fn exclusions_reach_every_live_stream_without_stopping_it() {
    let mut fixture = fixture(|_| {});
    let window_calls = Arc::new(Mutex::new(Vec::new()));
    let (sender, receiver) = mpsc::channel();
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    fs::write(fixture.active.dir.join("window.mp4"), b"not a movie").unwrap();
    fixture.active.names.videos.push("window.mp4".into());
    fixture.active.sources.insert(
        0,
        SourceRun {
            source: Source::Window(9),
            label: Some("Terminal — zsh".into()),
            name: "window.mp4".into(),
            path: fixture.active.dir.join("window.mp4"),
            stream: Box::new(FakeStream {
                calls: Arc::clone(&window_calls),
                events: sender,
                finish_after: Duration::from_millis(10),
                detach_blocks: Duration::ZERO,
                detach_fails: false,
                outcome: Outcome::Finish,
                stop_hangs: false,
                exclude_fails: true,
            }),
            events: RecordingEvents::new(receiver),
            first_frame: Arc::new(Mutex::new(FirstFrame::default())),
            attached: fixture.active.anchor,
            width: 100,
            height: 100,
            scale: Some(2.0),
            rect,
            audio_tracks: Vec::new(),
        },
    );
    let calls_log = Arc::clone(&fixture.calls);
    let recording = recording(fixture.active);

    let exclude = Exclusions {
        windows: vec![4, 5],
        apps: Vec::new(),
    };
    assert!(matches!(
        recording.set_exclusions(&exclude),
        Err(Error::Exclusion(message)) if message == "the display is gone"
    ));
    assert_eq!(calls(&calls_log), [Call::Exclude(vec![4, 5])]);
    assert_eq!(calls(&window_calls), [Call::Exclude(vec![4, 5])]);
    recording
        .set_exclusions(&Exclusions::default())
        .unwrap_err();
    assert_eq!(
        calls(&calls_log),
        [Call::Exclude(vec![4, 5]), Call::Exclude(Vec::new())]
    );

    let finished = recording.stop().wait().unwrap();
    assert_eq!(finished.error(), None);
    assert_eq!(
        calls(&calls_log)[2..],
        [
            Call::Detach,
            Call::RemoveHandlers,
            Call::OutputFinished,
            Call::JoinOutput,
            Call::Stop
        ]
    );
}

#[test]
fn a_failed_output_is_reported_and_the_stream_still_stops() {
    let fixture = fixture(|stream| stream.outcome = Outcome::Fail);
    let calls_log = Arc::clone(&fixture.calls);
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert_eq!(finished.error(), Some("recording failed: encoder failed"));
    assert_eq!(calls(&calls_log).last(), Some(&Call::Stop));
}

#[test]
fn a_system_stream_stop_keeps_a_file_the_output_still_finishes() {
    let fixture = fixture(|_| {});
    fixture
        .events
        .send(RecordingEvent::StreamStopped(
            "stopped by the system".into(),
        ))
        .unwrap();
    let calls_log = Arc::clone(&fixture.calls);
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert_eq!(finished.error(), None);
    assert!(!calls(&calls_log).contains(&Call::Stop));
    assert!(finished.video(0).unwrap().exists());
}

#[test]
fn a_hung_stream_stop_is_bounded() {
    let fixture = fixture(|stream| stream.stop_hangs = true);
    let started = Instant::now();
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(
        finished.error(),
        Some(
            "failed to stop recording: ScreenCaptureKit stopped responding while stopping the recording"
        )
    );
}

#[test]
fn a_named_manifest_is_written_under_its_name() {
    let mut fixture = fixture(|_| {});
    fixture.active.names.manifest = Some("take-1.capture.json".into());
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert!(!finished.dir.join(MANIFEST_NAME).exists());
    let manifest = Manifest::read_file(&finished.dir.join("take-1.capture.json")).unwrap();
    assert_eq!(manifest, finished.manifest);
}

#[test]
fn markers_and_metadata_round_trip_through_manifest() {
    let mut fixture = fixture(|_| {});
    fixture.active.sources[0].label = Some("Editor — main.rs".into());
    let anchor = fixture.active.anchor;
    let mark_time = HostTime::from_nanos(anchor.as_nanos() + 250_000_000);
    let mut active_recording = recording(fixture.active);
    active_recording.mark_at(mark_time, "intro");

    let finished = active_recording.stop().wait().unwrap();
    assert!(
        finished
            .manifest
            .started_at
            .as_deref()
            .is_some_and(|s| s.ends_with('Z'))
    );
    assert_eq!(
        finished.manifest.sources[0].label.as_deref(),
        Some("Editor — main.rs")
    );
    assert_eq!(finished.manifest.sources[0].scale, Some(2.0));
    assert_eq!(
        finished.manifest.markers,
        vec![Marker {
            host_ns: mark_time.as_nanos(),
            label: "intro".into(),
        }]
    );
}

#[test]
fn an_output_that_never_reports_times_out() {
    let mut fixture = fixture(|stream| stream.outcome = Outcome::Silent);
    fixture.active.timeouts.callback = Duration::from_millis(50);
    let calls_log = Arc::clone(&fixture.calls);
    let finished = recording(fixture.active).stop().wait().unwrap();
    assert_eq!(
        finished.error(),
        Some("timed out waiting for recording finalization")
    );
    assert_eq!(calls(&calls_log).last(), Some(&Call::Stop));
}

#[test]
fn cancel_removes_the_files_and_writes_no_manifest() {
    let fixture = fixture(|_| {});
    let dir = fixture.active.dir.clone();
    let mut finishing = recording(fixture.active).cancel();
    let finished = loop {
        if let Some(result) = finishing.try_wait() {
            break result.unwrap();
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert!(finishing.try_wait().is_none());
    assert!(!dir.join("recording.mp4").exists());
    assert!(!dir.join(MANIFEST_NAME).exists());
    assert_eq!(finished.manifest.sources.len(), 1);
}

#[test]
fn recording_errors_outrank_ancillary_stop_errors() {
    let error = preferred_stop_error(
        Some(Error::Recording("encoder failed".into())),
        Some(Error::Stop("handler removal failed".into())),
    );
    assert!(matches!(error, Some(Error::Recording(message)) if message == "encoder failed"));

    let error = preferred_stop_error(
        Some(Error::FinishTimeout),
        Some(Error::Stop("stream stop failed".into())),
    );
    assert!(matches!(error, Some(Error::FinishTimeout)));
}

#[test]
fn system_stream_stop_is_distinct_from_output_failure() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(RecordingEvent::StreamStopped("stopped by system".into()))
        .unwrap();
    sender.send(RecordingEvent::Finished).unwrap();
    let mut events = RecordingEvents::new(receiver);

    assert!(matches!(
        events.health(),
        Err(Error::StreamStopped(message)) if message == "stopped by system"
    ));
    assert!(matches!(
        events.recv_timeout(Duration::ZERO),
        Ok(RecordingEvent::StreamStopped(_))
    ));
    assert!(matches!(
        events.recv_timeout(Duration::ZERO),
        Ok(RecordingEvent::Finished)
    ));
}

#[test]
fn health_reports_failure_without_consuming_the_finalization_event() {
    let (sender, receiver) = mpsc::channel();
    sender.send(RecordingEvent::Started).unwrap();
    sender
        .send(RecordingEvent::Failed("encoder failed".into()))
        .unwrap();
    let mut events = RecordingEvents::new(receiver);

    assert!(matches!(
        events.health(),
        Err(Error::Recording(message)) if message == "encoder failed"
    ));
    assert!(matches!(
        events.health(),
        Err(Error::Recording(message)) if message == "encoder failed"
    ));
    assert!(matches!(
        events.recv_timeout(Duration::ZERO),
        Ok(RecordingEvent::Started)
    ));
    assert!(matches!(
        events.recv_timeout(Duration::ZERO),
        Ok(RecordingEvent::Failed(message)) if message == "encoder failed"
    ));
}

#[test]
fn stop_stream_within_reports_an_unresponsive_stop() {
    let result = stop_stream_within(
        Box::new(|| {
            thread::sleep(Duration::from_secs(2));
            Ok(())
        }),
        Duration::from_millis(20),
    );
    assert_eq!(result, Err(STREAM_STOP_UNRESPONSIVE.to_owned()));
    assert_eq!(
        stop_stream_within(Box::new(|| Err("no".into())), Duration::from_secs(1)),
        Err("no".to_owned())
    );
}

fn plan(dir: &Path) -> Plan {
    Plan {
        sources: vec![Source::Display(1).into()],
        cursor: CursorDrawing::Hidden,
        audio: AudioPlan::default(),
        exclude: Exclusions::default(),
        fps: 60,
        dir: dir.to_path_buf(),
        names: Names {
            videos: vec!["recording.mp4".into()],
            ..Names::default()
        },
    }
}

#[test]
fn a_movie_hex_encodes_refuses_a_microphone_device() {
    for encoder in [crate::Encoder::H264, crate::Encoder::Hevc] {
        let dir = crate::test_dir::tempdir().unwrap();
        let mut plan = plan(dir.path());
        plan.sources[0].encoder = encoder;
        plan.audio.mic = crate::Mic::Device {
            id: "any".into(),
            warmup: Duration::ZERO,
        };
        assert!(matches!(
            crate::Recorder::start(plan),
            Err(crate::Error::ConfigureRecording(_))
        ));
    }
}

#[test]
fn an_invalid_plan_is_refused_before_touching_the_screen() {
    let dir = crate::test_dir::tempdir().unwrap();
    let mut zero_fps = plan(dir.path());
    zero_fps.fps = 0;
    assert!(matches!(
        crate::Recorder::start(zero_fps),
        Err(Error::InvalidFrameRate)
    ));

    let mut duplicates = plan(dir.path());
    duplicates.sources = vec![Source::Display(1).into(), Source::Display(1).into()];
    duplicates.names.videos = vec!["a.mp4".into(), "b.mp4".into()];
    assert!(matches!(
        crate::Recorder::start(duplicates),
        Err(Error::DuplicateSources)
    ));

    fs::write(dir.path().join("recording.mp4"), b"keep me").unwrap();
    assert!(matches!(
        crate::Recorder::start(plan(dir.path())),
        Err(Error::Output(error)) if error.kind() == std::io::ErrorKind::AlreadyExists
    ));
    assert_eq!(
        fs::read(dir.path().join("recording.mp4")).unwrap(),
        b"keep me"
    );
}

#[test]
fn first_frame_records_the_first_display_time_at_or_after_attachment() {
    let mut ff = FirstFrame::default();
    let valid_pts = CMTime::new(0, 60_000);
    ff.observe_frame(Some(SCFrameStatus::Complete), valid_pts, Some(50));
    assert_eq!(ff.first, None, "unarmed frames are ignored");
    ff.arm(100);
    ff.observe_frame(Some(SCFrameStatus::Complete), valid_pts, Some(99));
    assert_eq!(ff.first, None, "pre-attachment frames are ignored");
    ff.observe_frame(Some(SCFrameStatus::Blank), valid_pts, Some(105));
    assert_eq!(ff.first, None, "blank frames do not anchor time zero");
    ff.observe_frame(Some(SCFrameStatus::Complete), valid_pts, Some(120));
    assert_eq!(ff.first, Some(120));
    ff.observe_frame(Some(SCFrameStatus::Complete), valid_pts, Some(140));
    assert_eq!(ff.close(), Some(120));
}
