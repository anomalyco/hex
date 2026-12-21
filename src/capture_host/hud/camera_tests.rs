#![allow(clippy::unwrap_used)]
mod failures;
mod lifecycle;
mod validation;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use scrawl_capture::capture::hud_camera::{
    CAMERA_DEFAULT, CAMERA_NONE, CameraError, CameraErrorCode, CameraPreviewFrame, CameraSpan,
    CameraStateEvent, CameraStateReason, CameraTrack as WorkerCameraTrack,
};
use scrawl_capture::hud_fx::{CameraFrame, CameraSpan as MetaSpan, Timeline};

use super::super::tests::{FakeTimeline, temp_dir, wait_for_last};
use super::camera::{
    self, CameraAbort, CameraBackend, CameraFactory, CameraOutput, TestCameraGuard,
};
use super::tests::ManifestEngine;
use crate::app_settings::{MaxResolution, RecordKind, RecordingCodec, RecordingQuality};
use crate::audio::CaptureInstant;
use crate::capture_host::{CaptureCommand, CaptureHost};
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudAckBody, HudCameraFrame, HudCommand, HudCommandBody, HudDisplay, HudError,
    HudInputChannel, HudOptions, HudSelection, HudStartSpec, HudStatus,
};
use crate::screenshots::hud_effects::{
    ClickEvent, EFFECTS_SCHEMA_VERSION, EffectMask, EffectsData, SelectionRect,
};

const MANIFEST: &str = r#"{
    "version": 1,
    "clock": "mach_host_ns",
    "anchor_ns": 5000000000,
    "sources": [{
        "source": { "kind": "display", "id": 1 },
        "file": "recording.mp4",
        "start_ns": 5000000100,
        "duration_ms": 1000,
        "width": 640,
        "height": 360,
        "scale": 2.0,
        "frame": { "x": 10.0, "y": 20.0, "width": 320.0, "height": 180.0 },
        "audio_tracks": []
    }],
    "files": [],
    "audio_gaps": [],
    "missing_permissions": []
}"#;

fn display() -> HudDisplay {
    HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1280.0, 800.0],
        visible_frame: [0.0, 24.0, 1280.0, 776.0],
        scale: 2.0,
        safe_top: 24.0,
    }
}

fn start_spec(camera: &str, camera_on: bool, camera_frame: HudCameraFrame) -> HudStartSpec {
    HudStartSpec {
        target: RecordKind::Area,
        selection: HudSelection::area(display(), [10.0, 20.0, 400.0, 300.0]),
        options: HudOptions {
            scale_to_1x: true,
            max_resolution: MaxResolution::P1080,
            fps: 30,
            codec: RecordingCodec::Hevc,
            quality: RecordingQuality::Low,
        },
        clicks: false,
        keys: false,
        microphone: CAMERA_NONE.to_owned(),
        microphone_on: false,
        system_audio_on: false,
        camera: camera.to_owned(),
        camera_on,
        camera_frame,
    }
}

fn effects_data(with_click: bool) -> EffectsData {
    EffectsData {
        version: EFFECTS_SCHEMA_VERSION,
        session_id: 9,
        generation: 4,
        start_host_ns: 5_000_000_000,
        stop_host_ns: 6_000_000_000,
        target: SelectionRect {
            x: 10.0,
            y: 20.0,
            width: 400.0,
            height: 300.0,
        },
        enabled: EffectMask {
            clicks: with_click,
            keys: false,
            drawing: true,
        },
        captured: EffectMask {
            clicks: with_click,
            keys: false,
            drawing: false,
        },
        dropped: Default::default(),
        clicks: if with_click {
            vec![ClickEvent {
                x: 12.0,
                y: 30.0,
                host_ns: 5_500_000_000,
            }]
        } else {
            Vec::new()
        },
        keys: Vec::new(),
        strokes: Vec::new(),
    }
}

fn write_manifest(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("capture.json"), MANIFEST).unwrap();
}

fn write_camera_file(path: &Path) {
    std::fs::write(path, b"fake-camera").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
}

#[cfg(unix)]
fn file_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn start_take(
    host: &mut CaptureHost,
    audio: &FakeTimeline,
    spec: HudStartSpec,
    session: u64,
    generation: u64,
) -> PathBuf {
    host.command(
        CaptureCommand::Hud(HudCommand::new(
            1,
            session,
            generation,
            HudCommandBody::Start(spec),
        )),
        audio,
    );
    for _ in 0..400 {
        host.reap(CaptureInstant::now(), audio);
        if host
            .hud
            .active
            .as_ref()
            .is_some_and(|take| take.start_acknowledged)
        {
            return host
                .active
                .as_ref()
                .expect("HUD capture active")
                .bundle
                .clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("HUD take never started");
}

fn finish_take(
    host: &mut CaptureHost,
    audio: &FakeTimeline,
    bundle: &Path,
    cmd_id: u64,
    session: u64,
    generation: u64,
    stop_ns: u64,
) {
    host.hud_command(
        HudCommand::new(cmd_id, session, generation, HudCommandBody::Finish),
        CaptureInstant::from_nanos(stop_ns),
        audio,
    )
    .unwrap();
    let last = wait_for_last(host, audio, bundle, true);
    assert_eq!(last.stage, "done");
}

fn discard_take(
    host: &mut CaptureHost,
    audio: &FakeTimeline,
    cmd_id: u64,
    session: u64,
    generation: u64,
    stop_ns: u64,
) {
    host.hud_command(
        HudCommand::new(cmd_id, session, generation, HudCommandBody::Discard),
        CaptureInstant::from_nanos(stop_ns),
        audio,
    )
    .unwrap();
}

fn set_camera(
    host: &mut CaptureHost,
    audio: &FakeTimeline,
    cmd_id: u64,
    session: u64,
    generation: u64,
    on: bool,
) {
    host.hud_command(
        HudCommand::new(
            cmd_id,
            session,
            generation,
            HudCommandBody::SetInput {
                channel: HudInputChannel::Camera,
                on,
            },
        ),
        CaptureInstant::now(),
        audio,
    )
    .unwrap();
}

fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !ready() {
        if Instant::now() >= deadline {
            panic!("timed out waiting for camera state");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_event(
    events: &std::sync::mpsc::Receiver<TestEvent>,
    mut matches: impl FnMut(&TestEvent) -> bool,
) -> TestEvent {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for camera event");
        }
        match events.recv_timeout(remaining) {
            Ok(event) if matches(&event) => return event,
            Ok(_) => {}
            Err(_) => panic!("camera event channel closed"),
        }
    }
}

fn wait_ack(events: &std::sync::mpsc::Receiver<TestEvent>, cmd_id: u64) -> HudAck {
    match wait_event(
        events,
        |event| matches!(event, TestEvent::Ack(ack) if ack.cmd_id == cmd_id),
    ) {
        TestEvent::Ack(ack) => ack,
        _ => unreachable!(),
    }
}

fn wait_notice(
    events: &std::sync::mpsc::Receiver<TestEvent>,
    session: u64,
    generation: u64,
    on: bool,
    code: Option<&str>,
) -> HudStatus {
    match wait_event(events, |event| {
        matches!(
            event,
            TestEvent::Notice(HudStatus::Input {
                session_id,
                generation: notice_generation,
                channel: HudInputChannel::Camera,
                on: notice_on,
                reason,
            }) if *session_id == session
                && *notice_generation == generation
                && *notice_on == on
                && reason.as_ref().map(|error| error.code) == code
        )
    }) {
        TestEvent::Notice(status) => status,
        _ => unreachable!(),
    }
}

fn wait_preview(
    events: &std::sync::mpsc::Receiver<TestEvent>,
    session: u64,
    generation: u64,
    present: bool,
) -> Option<CameraPreviewFrame> {
    match wait_event(events, |event| {
        matches!(
            event,
            TestEvent::Preview {
                session_id,
                generation: preview_generation,
                frame,
            } if *session_id == session
                && *preview_generation == generation
                && frame.is_some() == present
        )
    }) {
        TestEvent::Preview { frame, .. } => frame,
        _ => unreachable!(),
    }
}

struct FakeCameraInner {
    enable_outcome: Result<(), CameraErrorCode>,
    disable_outcome: Result<(), CameraErrorCode>,
    finish_outcome: Option<CameraErrorCode>,
    block_enable: bool,
    waiting: bool,
    latest_frame: Option<CameraPreviewFrame>,
    states: VecDeque<CameraStateEvent>,
    first_host_ns: u64,
    spans: Vec<CameraSpan>,
}

struct FakeCameraShared {
    inner: Mutex<FakeCameraInner>,
    cond: Condvar,
    aborted: AtomicBool,
    begin_paths: Mutex<Vec<PathBuf>>,
    enable_requests: Mutex<Vec<String>>,
    disable_calls: AtomicUsize,
    cancel_calls: AtomicUsize,
    dropped_calls: AtomicUsize,
}

impl FakeCameraShared {
    fn new() -> Arc<Self> {
        let first_host_ns = 5_000_000_200;
        Arc::new(Self {
            inner: Mutex::new(FakeCameraInner {
                enable_outcome: Ok(()),
                disable_outcome: Ok(()),
                finish_outcome: None,
                block_enable: false,
                waiting: false,
                latest_frame: None,
                states: VecDeque::new(),
                first_host_ns,
                spans: vec![CameraSpan {
                    start_ns: first_host_ns,
                    end_ns: first_host_ns + 5_000_000_000,
                }],
            }),
            cond: Condvar::new(),
            aborted: AtomicBool::new(false),
            begin_paths: Mutex::new(Vec::new()),
            enable_requests: Mutex::new(Vec::new()),
            disable_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
            dropped_calls: AtomicUsize::new(0),
        })
    }

    fn set_enable_outcome(&self, code: CameraErrorCode) {
        self.inner.lock().unwrap().enable_outcome = Err(code);
    }

    fn set_disable_outcome(&self, code: CameraErrorCode) {
        self.inner.lock().unwrap().disable_outcome = Err(code);
    }

    fn set_finish_outcome(&self, code: Option<CameraErrorCode>) {
        self.inner.lock().unwrap().finish_outcome = code;
    }

    fn dropped_calls(&self) -> usize {
        self.dropped_calls.load(Ordering::Acquire)
    }

    fn simulate_writer_failure(&self, host_ns: u64) {
        let path = self.begin_paths.lock().unwrap().last().cloned();
        if let Some(path) = path {
            let _ = std::fs::remove_file(path);
        }
        self.set_finish_outcome(Some(CameraErrorCode::WriteFailed));
        self.push_state(CameraStateEvent {
            on: false,
            reason: CameraStateReason::Error,
            device_id: None,
            device_name: None,
            host_ns: Some(host_ns),
            span_end_ns: Some(host_ns),
            code: Some(CameraErrorCode::WriteFailed),
        });
    }

    fn block_enable(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.block_enable = true;
        inner.waiting = false;
    }

    fn release_enable(&self) {
        self.inner.lock().unwrap().block_enable = false;
        self.cond.notify_all();
    }

    fn wait_until_waiting(&self) {
        wait_until(|| self.inner.lock().unwrap().waiting);
    }

    fn set_latest_frame(&self, frame: Option<CameraPreviewFrame>) {
        self.inner.lock().unwrap().latest_frame = frame;
    }

    fn push_state(&self, event: CameraStateEvent) {
        self.inner.lock().unwrap().states.push_back(event);
    }

    fn abort(&self) {
        self.aborted.store(true, Ordering::Release);
        self.cond.notify_all();
    }

    fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::Acquire)
    }

    fn begin_paths(&self) -> Vec<PathBuf> {
        self.begin_paths.lock().unwrap().clone()
    }

    fn enable_requests(&self) -> Vec<String> {
        self.enable_requests.lock().unwrap().clone()
    }

    fn cancel_calls(&self) -> usize {
        self.cancel_calls.load(Ordering::Acquire)
    }
}

struct FakeAbort(Arc<FakeCameraShared>);

impl CameraAbort for FakeAbort {
    fn abort(&self) {
        self.0.abort();
    }
}

struct FakeCamera {
    shared: Arc<FakeCameraShared>,
    out: Option<PathBuf>,
    created: bool,
    completed: bool,
}

impl FakeCamera {
    fn new(shared: Arc<FakeCameraShared>) -> Self {
        Self {
            shared,
            out: None,
            created: false,
            completed: false,
        }
    }
}

impl CameraBackend for FakeCamera {
    fn begin(&mut self, out: &Path) -> Result<(), CameraError> {
        self.shared
            .begin_paths
            .lock()
            .unwrap()
            .push(out.to_path_buf());
        self.out = Some(out.to_path_buf());
        Ok(())
    }

    fn enable(&mut self, device: &str) -> Result<(), CameraError> {
        self.shared
            .enable_requests
            .lock()
            .unwrap()
            .push(device.to_owned());
        if self.shared.is_aborted() {
            return Err(CameraError::new(CameraErrorCode::Cancelled));
        }
        let outcome = {
            let mut inner = self.shared.inner.lock().unwrap();
            if inner.block_enable {
                inner.waiting = true;
                self.shared.cond.notify_all();
                while inner.block_enable && !self.shared.is_aborted() {
                    let (next, _) = self
                        .shared
                        .cond
                        .wait_timeout(inner, Duration::from_millis(10))
                        .unwrap();
                    inner = next;
                }
                inner.waiting = false;
                if self.shared.is_aborted() {
                    return Err(CameraError::new(CameraErrorCode::Cancelled));
                }
            }
            inner.enable_outcome
        };
        outcome.map_err(CameraError::new)?;
        if let Some(out) = &self.out {
            write_camera_file(out);
            self.created = true;
        }
        Ok(())
    }

    fn disable(&mut self) -> Result<(), CameraError> {
        self.shared.disable_calls.fetch_add(1, Ordering::AcqRel);
        let outcome = self.shared.inner.lock().unwrap().disable_outcome;
        outcome.map_err(CameraError::new)
    }

    fn finish(self: Box<Self>) -> Result<WorkerCameraTrack, CameraError> {
        let mut this = self;
        this.completed = true;
        let finish_outcome = this.shared.inner.lock().unwrap().finish_outcome;
        if let Some(code) = finish_outcome {
            if this.created
                && let Some(out) = &this.out
            {
                let _ = std::fs::remove_file(out);
            }
            return Err(CameraError::new(code));
        }
        if !this.created {
            return Ok(WorkerCameraTrack {
                path: None,
                first_host_ns: None,
                active_spans: Vec::new(),
                frame_count: 0,
                width: None,
                height: None,
                dropped_frames: 0,
            });
        }
        let out = this.out.clone().expect("begin path");
        let (first_host_ns, active_spans) = {
            let inner = this.shared.inner.lock().unwrap();
            (inner.first_host_ns, inner.spans.clone())
        };
        Ok(WorkerCameraTrack {
            path: Some(out),
            first_host_ns: Some(first_host_ns),
            active_spans,
            frame_count: 1,
            width: Some(640),
            height: Some(480),
            dropped_frames: 0,
        })
    }

    fn cancel(self: Box<Self>) {
        let mut this = self;
        this.shared.cancel_calls.fetch_add(1, Ordering::AcqRel);
        this.completed = true;
        if this.created
            && let Some(out) = &this.out
        {
            let _ = std::fs::remove_file(out);
        }
    }

    fn latest_frame(&self) -> Option<CameraPreviewFrame> {
        self.shared.inner.lock().unwrap().latest_frame.clone()
    }

    fn try_recv_state(&mut self) -> Option<CameraStateEvent> {
        self.shared.inner.lock().unwrap().states.pop_front()
    }
}

impl Drop for FakeCamera {
    fn drop(&mut self) {
        if !self.completed {
            self.shared.dropped_calls.fetch_add(1, Ordering::AcqRel);
            if self.created
                && let Some(out) = &self.out
            {
                let _ = std::fs::remove_file(out);
            }
        }
    }
}

struct FakeSetup {
    shared: Arc<FakeCameraShared>,
    events: std::sync::mpsc::Receiver<TestEvent>,
    _guard: TestCameraGuard,
}

fn fake_setup() -> FakeSetup {
    let shared = FakeCameraShared::new();
    let (sender, events) = std::sync::mpsc::channel();
    let output = test_output_from_sender(sender);
    let factory_shared = Arc::clone(&shared);
    let factory: CameraFactory = Arc::new(move || {
        let backend: Box<dyn CameraBackend> =
            Box::new(FakeCamera::new(Arc::clone(&factory_shared)));
        let abort: Arc<dyn CameraAbort> = Arc::new(FakeAbort(Arc::clone(&factory_shared)));
        Ok::<_, CameraError>((backend, abort))
    });
    let guard = camera::install_test_camera(factory, output);
    FakeSetup {
        shared,
        events,
        _guard: guard,
    }
}

#[cfg(test)]
enum TestEvent {
    Ack(HudAck),
    Notice(HudStatus),
    Preview {
        session_id: u64,
        generation: u64,
        frame: Option<CameraPreviewFrame>,
    },
}

#[cfg(test)]
struct TestOutput {
    sender: Mutex<std::sync::mpsc::Sender<TestEvent>>,
}

#[cfg(test)]
impl TestOutput {
    fn send(&self, event: TestEvent) {
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _ = sender.send(event);
    }
}

#[cfg(test)]
impl CameraOutput for TestOutput {
    fn ack(&self, ack: HudAck) {
        self.send(TestEvent::Ack(ack));
    }

    fn notice(&self, status: HudStatus) {
        self.send(TestEvent::Notice(status));
    }

    fn preview(&self, session_id: u64, generation: u64, frame: Option<CameraPreviewFrame>) {
        self.send(TestEvent::Preview {
            session_id,
            generation,
            frame,
        });
    }
}

#[cfg(test)]
fn test_output_from_sender(sender: std::sync::mpsc::Sender<TestEvent>) -> Arc<dyn CameraOutput> {
    Arc::new(TestOutput {
        sender: Mutex::new(sender),
    })
}

struct EffectsSeam;

impl Drop for EffectsSeam {
    fn drop(&mut self) {
        super::finish::reset_test_effects();
    }
}

fn effects_seam() -> EffectsSeam {
    super::finish::reset_test_effects();
    EffectsSeam
}
