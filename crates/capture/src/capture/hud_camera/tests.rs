use super::model::*;
use super::protocol::*;
use super::worker::CameraWorker;

#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::{Duration, Instant};

fn valid_track_wire() -> WireTrack {
    WireTrack {
        path: Some("/bundle/camera.mov".into()),
        first_host_ns: Some(5_000_000_000),
        active_spans: vec![
            WireSpan {
                start_ns: 5_000_000_000,
                end_ns: 5_200_000_000,
            },
            WireSpan {
                start_ns: 5_300_000_000,
                end_ns: 5_500_000_000,
            },
        ],
        frame_count: 12,
        width: Some(640),
        height: Some(480),
        dropped_frames: 2,
    }
}

#[test]
fn base64_decodes_preview_vectors_and_rejects_malformed_input() {
    assert_eq!(decode_base64("").unwrap(), b"");
    assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
    assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
    assert_eq!(decode_base64("TQ==").unwrap(), b"M");
    assert_eq!(decode_base64("SGVsbG8=").unwrap(), b"Hello");
    for bad in ["TQ=", "====", "!!!!", "TQ==TQ==", "TWFu\n"] {
        assert!(decode_base64(bad).is_none(), "{bad:?} must be rejected");
    }
    let max = "A".repeat(MAX_PREVIEW_BASE64 + 4);
    assert!(decode_base64(&max).is_none());
}

#[test]
fn commands_serialize_with_the_stable_wire_fields() {
    let line = WireCommand::Begin {
        cmd_id: 7,
        out: "/bundle/camera.mov".into(),
    }
    .line()
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["cmd"], "begin");
    assert_eq!(value["cmd_id"], 7);
    assert_eq!(value["out"], "/bundle/camera.mov");

    let line = WireCommand::Enable {
        cmd_id: 8,
        device: "default".into(),
    }
    .line()
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["cmd"], "enable");
    assert_eq!(value["cmd_id"], 8);
    assert_eq!(value["device"], "default");

    for (command, name) in [
        (WireCommand::Disable { cmd_id: 9 }, "disable"),
        (WireCommand::Stop { cmd_id: 10 }, "stop"),
        (WireCommand::Cancel { cmd_id: 11 }, "cancel"),
    ] {
        assert_eq!(
            command.cmd_id(),
            serde_json::from_str::<serde_json::Value>(&command.line().unwrap()).unwrap()["cmd_id"]
                .as_u64()
                .unwrap()
        );
        let value: serde_json::Value = serde_json::from_str(&command.line().unwrap()).unwrap();
        assert_eq!(value["cmd"], name);
    }
}

#[test]
fn ack_event_parses_enable_disable_and_track() {
    let enable: WireEvent = serde_json::from_str(
        r#"{"event":"ack","cmd_id":2,"ok":true,"state":"on","device_id":"id-1","device_name":"Camera","span_start_ns":100,"already_on":false}"#,
    )
    .unwrap();
    let WireEvent::Ack {
        cmd_id,
        ok,
        code,
        state,
        device_id,
        device_name,
        span_start_ns,
        span_end_ns,
        was_on,
        already_on,
        track,
    } = enable
    else {
        panic!("expected ack");
    };
    let data = WireAckData::from_fields(
        cmd_id,
        ok,
        code,
        state,
        device_id,
        device_name,
        span_start_ns,
        span_end_ns,
        was_on,
        already_on,
        track,
    )
    .unwrap();
    assert_eq!(data.cmd_id, 2);
    assert!(data.ok);
    assert_eq!(data.ack.device_id.as_deref(), Some("id-1"));
    assert_eq!(data.ack.span_start_ns, Some(100));
    assert_eq!(data.ack.already_on, Some(false));

    let stop: WireEvent = serde_json::from_str(
        r#"{"event":"ack","cmd_id":4,"ok":true,"state":"finished","track":{"path":"/bundle/camera.mov","first_host_ns":5000000000,"active_spans":[{"start_ns":5000000000,"end_ns":5200000000},{"start_ns":5300000000,"end_ns":5500000000}],"frame_count":12,"width":640,"height":480,"dropped_frames":2}}"#,
    )
    .unwrap();
    let WireEvent::Ack {
        cmd_id,
        ok,
        code,
        state,
        device_id,
        device_name,
        span_start_ns,
        span_end_ns,
        was_on,
        already_on,
        track,
    } = stop
    else {
        panic!("expected ack");
    };
    let data = WireAckData::from_fields(
        cmd_id,
        ok,
        code,
        state,
        device_id,
        device_name,
        span_start_ns,
        span_end_ns,
        was_on,
        already_on,
        track,
    )
    .unwrap();
    let track = data.ack.track.expect("track");
    assert_eq!(
        track.path.as_deref(),
        Some(std::path::Path::new("/bundle/camera.mov"))
    );
    assert_eq!(track.first_host_ns, Some(5_000_000_000));
    assert_eq!(
        track.active_spans,
        vec![
            CameraSpan::new(5_000_000_000, 5_200_000_000).unwrap(),
            CameraSpan::new(5_300_000_000, 5_500_000_000).unwrap(),
        ]
    );
    assert_eq!(track.frame_count, 12);
    assert_eq!(track.width, Some(640));
    assert_eq!(track.height, Some(480));
    assert_eq!(track.dropped_frames, 2);
    assert!(track.spans_are_valid());
}

#[test]
fn state_and_frame_events_parse_without_content_in_state() {
    let state: WireEvent = serde_json::from_str(
        r#"{"event":"state","on":false,"reason":"disconnected","device_id":"id-1","device_name":"Camera","span_end_ns":999}"#,
    )
    .unwrap();
    let WireEvent::State {
        on,
        reason,
        device_id,
        device_name,
        host_ns,
        span_end_ns,
        code,
    } = state
    else {
        panic!("expected state");
    };
    let event = parse_state(
        on,
        reason,
        device_id,
        device_name,
        host_ns,
        span_end_ns,
        code,
    );
    assert!(!event.on);
    assert_eq!(event.reason, CameraStateReason::Disconnected);
    assert_eq!(event.device_id.as_deref(), Some("id-1"));
    assert_eq!(event.span_end_ns, Some(999));

    let error_state: WireEvent = serde_json::from_str(
        r#"{"event":"state","on":false,"reason":"error","code":"write_failed"}"#,
    )
    .unwrap();
    let WireEvent::State {
        on,
        reason,
        device_id,
        device_name,
        host_ns,
        span_end_ns,
        code,
    } = error_state
    else {
        panic!("expected state");
    };
    let event = parse_state(
        on,
        reason,
        device_id,
        device_name,
        host_ns,
        span_end_ns,
        code,
    );
    assert_eq!(event.reason, CameraStateReason::Error);
    assert_eq!(event.code, Some(CameraErrorCode::WriteFailed));

    let frame: WireEvent = serde_json::from_str(
        r#"{"event":"frame","host_ns":42,"width":320,"height":180,"jpeg_b64":"TWFu"}"#,
    )
    .unwrap();
    let WireEvent::Frame {
        host_ns,
        width,
        height,
        jpeg_b64,
    } = frame
    else {
        panic!("expected frame");
    };
    assert_eq!((host_ns, width, height), (42, 320, 180));
    assert_eq!(decode_base64(&jpeg_b64).unwrap(), b"Man");

    assert!(matches!(
        serde_json::from_str::<WireEvent>(r#"{"event":"unknown"}"#).unwrap(),
        WireEvent::Unknown
    ));
}

#[test]
fn track_parsing_enforces_sorted_non_overlapping_half_open_spans() {
    let track = parse_track(valid_track_wire()).unwrap();
    assert!(track.spans_are_valid());
    assert!(track.metadata().is_some());

    let mut bad = valid_track_wire();
    bad.active_spans[0].start_ns = bad.first_host_ns.unwrap() - 1;
    assert!(parse_track(bad).is_err());

    let mut bad = valid_track_wire();
    bad.active_spans[1].start_ns = bad.active_spans[0].end_ns - 1;
    assert!(parse_track(bad).is_err());

    let mut bad = valid_track_wire();
    bad.active_spans[0].end_ns = bad.active_spans[0].start_ns;
    assert!(parse_track(bad).is_err());

    let mut bad = valid_track_wire();
    bad.first_host_ns = None;
    assert!(parse_track(bad).is_err());

    let mut bad = valid_track_wire();
    bad.frame_count = 0;
    assert!(parse_track(bad).is_err());

    let empty = WireTrack {
        path: None,
        first_host_ns: None,
        active_spans: Vec::new(),
        frame_count: 0,
        width: None,
        height: None,
        dropped_frames: 3,
    };
    let track = parse_track(empty).unwrap();
    assert!(track.path.is_none());
    assert!(track.first_host_ns.is_none());
    assert!(track.metadata().is_none());
    assert!(track.spans_are_valid());
}

#[test]
fn listing_parses_only_authorized_devices_and_marks_default() {
    let devices = parse_listing(
        br#"{"authorization":"authorized","default_id":"usb","devices":[{"id":"builtin","name":"FaceTime HD Camera","default":false},{"id":"usb","name":"USB Camera","default":true},{"id":"builtin","name":"Duplicate","default":true}]}"#,
    )
    .unwrap();
    assert!(devices.is_authorized());
    assert_eq!(devices.default_id.as_deref(), Some("usb"));
    assert_eq!(devices.devices.len(), 2);
    assert_eq!(devices.devices[0].id, "builtin");
    assert!(!devices.devices[0].is_default);
    assert!(devices.devices[1].is_default);

    let pending =
        parse_listing(br#"{"authorization":"not-determined","default_id":null,"devices":[]}"#)
            .unwrap();
    assert_eq!(pending.authorization, CameraAuthorization::NotDetermined);
    assert!(pending.devices.is_empty());
    assert!(pending.default_id.is_none());

    let smuggled = parse_listing(
        br#"{"authorization":"denied","default_id":"x","devices":[{"id":"x","name":"Camera"}]}"#,
    )
    .unwrap();
    assert!(smuggled.devices.is_empty());
    assert!(smuggled.default_id.is_none());

    let unknown = parse_listing(br#"{"authorization":"future"}"#).unwrap();
    assert_eq!(unknown.authorization, CameraAuthorization::Unknown);
    assert!(parse_listing(b"not json").is_err());
}

#[test]
fn devices_resolve_default_stable_id_and_name_priority() {
    let devices = CameraDevices {
        authorization: CameraAuthorization::Authorized,
        devices: vec![
            CameraDevice {
                id: "id-1".into(),
                name: "Same".into(),
                is_default: false,
            },
            CameraDevice {
                id: "id-2".into(),
                name: "Same".into(),
                is_default: true,
            },
        ],
        default_id: Some("id-2".into()),
    };
    assert_eq!(devices.find("id-1").unwrap().id, "id-1");
    assert_eq!(devices.find("default").unwrap().id, "id-2");
    assert_eq!(devices.find("Same").unwrap().id, "id-1");
    assert!(devices.find("none").is_none());
    assert!(devices.find("").is_none());
    assert!(devices.find("missing").is_none());
}

#[test]
fn track_queries_are_half_open_and_offset_rounds_signed_ms() {
    let track = CameraTrack {
        path: Some(std::path::PathBuf::from("/bundle/camera.mov")),
        first_host_ns: Some(4_950_000_000),
        active_spans: vec![
            CameraSpan::new(4_950_000_000, 5_100_000_000).unwrap(),
            CameraSpan::new(5_200_000_000, 5_300_000_000).unwrap(),
        ],
        frame_count: 5,
        width: Some(320),
        height: Some(240),
        dropped_frames: 0,
    };
    assert!(track.is_active_at(4_950_000_000));
    assert!(!track.is_active_at(5_100_000_000));
    assert!(!track.is_active_at(5_150_000_000));
    assert!(track.is_active_at(5_200_000_000));
    assert!(!track.is_active_at(5_300_000_000));
    assert_eq!(track.offset_ms_from(5_000_000_000), Some(-50));
    assert_eq!(track.offset_ms_from(4_950_000_000), Some(0));
    assert_eq!(track.host_at_movie_pts(0), Some(4_950_000_000));
    assert_eq!(track.host_at_movie_pts(150_000_000), Some(5_100_000_000));

    let rounding = CameraTrack {
        first_host_ns: Some(5_000_400_000),
        ..track.clone()
    };
    assert_eq!(rounding.offset_ms_from(5_000_000_000), Some(0));
    let half = CameraTrack {
        first_host_ns: Some(5_000_500_000),
        ..rounding.clone()
    };
    assert_eq!(half.offset_ms_from(5_000_000_000), Some(1));
    let half_negative = CameraTrack {
        first_host_ns: Some(4_999_500_000),
        ..half
    };
    assert_eq!(half_negative.offset_ms_from(5_000_000_000), Some(-1));

    let metadata = track.metadata().unwrap();
    assert_eq!(metadata.start_ns, 4_950_000_000);
    assert_eq!(metadata.spans, track.active_spans);
    let json: serde_json::Value = serde_json::to_value(&metadata).unwrap();
    assert_eq!(json["start_ns"], 4_950_000_000_u64);
    assert_eq!(json["spans"][0]["start_ns"], 4_950_000_000_u64);
    assert_eq!(json["spans"][0]["end_ns"], 5_100_000_000_u64);
    assert!(json.get("path").is_none());
}

#[test]
fn preview_frames_are_bounded_and_shared() {
    let frame = CameraPreviewFrame::new(10, 320, 180, vec![1, 2, 3]).unwrap();
    let clone = frame.clone();
    assert_eq!(clone.jpeg(), &[1, 2, 3]);
    assert_eq!(frame.jpeg_bytes(), 3);
    assert!(CameraPreviewFrame::new(10, 0, 180, vec![1]).is_none());
    assert!(CameraPreviewFrame::new(10, 8193, 180, vec![1]).is_none());
    assert!(CameraPreviewFrame::new(10, 320, 180, Vec::new()).is_none());
    assert!(CameraPreviewFrame::new(10, 320, 180, vec![0; MAX_PREVIEW_BYTES + 1]).is_none());
}

#[test]
fn error_and_authorization_codes_round_trip_known_values() {
    for code in [
        CameraErrorCode::PermissionDenied,
        CameraErrorCode::PermissionRestricted,
        CameraErrorCode::PermissionUnknown,
        CameraErrorCode::NotAuthorized,
        CameraErrorCode::NoCamera,
        CameraErrorCode::DeviceUnavailable,
        CameraErrorCode::ConfigurationFailed,
        CameraErrorCode::StartFailed,
        CameraErrorCode::OutputExists,
        CameraErrorCode::InvalidOutput,
        CameraErrorCode::InvalidState,
        CameraErrorCode::InvalidCommand,
        CameraErrorCode::Cancelled,
        CameraErrorCode::WriteFailed,
        CameraErrorCode::Stopped,
        CameraErrorCode::Busy,
        CameraErrorCode::HelperUnavailable,
        CameraErrorCode::Timeout,
        CameraErrorCode::Protocol,
        CameraErrorCode::Unsupported,
    ] {
        assert_eq!(CameraErrorCode::from_wire(code.as_str()), code);
        assert_eq!(CameraError::new(code).to_string(), code.as_str());
    }
    assert_eq!(
        CameraErrorCode::from_wire("future_code"),
        CameraErrorCode::Unknown
    );
    for auth in [
        CameraAuthorization::Authorized,
        CameraAuthorization::Denied,
        CameraAuthorization::Restricted,
        CameraAuthorization::NotDetermined,
    ] {
        assert_eq!(CameraAuthorization::from_wire(auth.as_str()), auth);
    }
    assert_eq!(
        CameraAuthorization::from_wire("not_determined"),
        CameraAuthorization::NotDetermined
    );
    assert_eq!(
        CameraAuthorization::from_wire("future"),
        CameraAuthorization::Unknown
    );
    assert_eq!(
        CameraStateReason::from_wire("stopped"),
        CameraStateReason::Stopped
    );
    assert_eq!(CameraStateReason::from_wire("future").as_str(), "future");
}

#[cfg(unix)]
struct SyntheticHelper {
    dir: PathBuf,
}

#[cfg(unix)]
impl SyntheticHelper {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "hex-camera-{tag}-{}-{}",
            std::process::id(),
            crate::pipeline::make_bundle_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn script(&self, template: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path("helper.sh");
        let body = template.replace("__DIR__", &self.dir.display().to_string());
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn wait_pid(&self, pid_file: &Path) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(text) = std::fs::read_to_string(pid_file)
                && let Ok(pid) = text.trim().parse::<u32>()
            {
                return pid;
            }
            assert!(Instant::now() < deadline, "helper pid file was not written");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(unix)]
impl Drop for SyntheticHelper {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
fn helper_alive(pid: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .arg("-0")
        .arg(pid.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
#[test]
fn abort_handle_interrupts_pending_enable_and_terminates_helper() {
    use std::sync::mpsc;

    let helper = SyntheticHelper::new("abort");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
while IFS= read -r line; do
  case "$line" in
    *'"begin"'*) printf '%s\n' '{"event":"ack","cmd_id":1,"ok":true,"state":"recording_ready"}' ;;
    *'"cancel"'*) printf 'cancel\n' > '__DIR__/cancel' ;;
  esac
done
"#,
    );
    let artifact = helper.path("camera.mov");
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_secs(1),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    worker.begin(&artifact).unwrap();
    std::fs::write(&artifact, b"partial").unwrap();
    let abort = worker.abort_handle();
    let (sender, receiver) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let joined = std::thread::spawn(move || {
        let result = worker.enable("default");
        let preview = worker.latest_frame().is_none();
        let on = worker.is_on();
        let device = worker.active_device().is_none();
        let later = worker.disable().map(|_| ()).unwrap_err().code();
        sender
            .send((result.map(|_| ()), preview, on, device, later))
            .unwrap();
        let _ = released.recv();
        drop(worker);
    });
    std::thread::sleep(Duration::from_millis(60));
    let started = Instant::now();
    abort.abort();
    abort.abort();
    let (result, preview, on, device, later) = receiver
        .recv_timeout(Duration::from_secs(3))
        .expect("enable returns after abort");
    assert_eq!(result.unwrap_err().code(), CameraErrorCode::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(preview && !on && device);
    assert_eq!(later, CameraErrorCode::Stopped);
    assert!(!helper_alive(pid), "helper pid {pid} survived abort");
    assert!(helper.path("cancel").is_file(), "abort must cancel helper");
    assert!(!artifact.exists(), "abort left an unfinalized artifact");
    release.send(()).unwrap();
    joined.join().unwrap();
    abort.abort();
}

#[cfg(unix)]
#[test]
fn enable_timeout_terminates_helper_without_hidden_capture() {
    let helper = SyntheticHelper::new("enable-timeout");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
IFS= read -r line || exit 0
if IFS= read -r line; then
  case "$line" in
    *'"cancel"'*) printf 'cancel\n' > '__DIR__/cancel' ;;
    *) printf 'capture\n' > '__DIR__/capture' ;;
  esac
else
  printf 'capture\n' > '__DIR__/capture'
fi
exit 0
"#,
    );
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_millis(150),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    let started = Instant::now();
    let error = worker.enable("default").unwrap_err();
    assert_eq!(error.code(), CameraErrorCode::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(
        !helper_alive(pid),
        "helper pid {pid} survived enable timeout"
    );
    assert!(
        helper.path("cancel").is_file(),
        "enable timeout must cancel the pending helper"
    );
    assert!(
        !helper.path("capture").exists(),
        "late authorization started hidden capture"
    );
    assert!(worker.latest_frame().is_none());
    assert!(!worker.is_on());
    assert!(worker.active_device().is_none());
    assert_eq!(
        worker.disable().unwrap_err().code(),
        CameraErrorCode::Stopped
    );
    assert!(!helper_alive(pid));
}

#[cfg(unix)]
#[test]
fn enable_malformed_ack_terminates_and_removes_artifact() {
    let helper = SyntheticHelper::new("enable-malformed");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":1,"ok":true,"state":"recording_ready"}'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":2,"ok":true,"state":"on"}'
while IFS= read -r line; do
  case "$line" in
    *'"cancel"'*) printf 'cancel\n' > '__DIR__/cancel' ;;
  esac
done
"#,
    );
    let artifact = helper.path("camera.mov");
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    worker.begin(&artifact).unwrap();
    std::fs::write(&artifact, b"partial").unwrap();
    assert!(artifact.is_file());
    let error = worker.enable("default").unwrap_err();
    assert_eq!(error.code(), CameraErrorCode::Protocol);
    assert!(!artifact.exists(), "malformed enable ack left artifact");
    assert!(
        !helper_alive(pid),
        "helper pid {pid} survived malformed ack"
    );
    assert!(helper.path("cancel").is_file());
    assert!(worker.latest_frame().is_none());
    assert!(!worker.is_on());
    assert!(worker.active_device().is_none());
    assert_eq!(
        worker.disable().unwrap_err().code(),
        CameraErrorCode::Stopped
    );
}

#[cfg(unix)]
#[test]
fn disable_malformed_ack_terminates_clears_preview_and_removes_artifact() {
    let helper = SyntheticHelper::new("disable-malformed");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":1,"ok":true,"state":"recording_ready"}'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"frame","host_ns":42,"width":2,"height":2,"jpeg_b64":"TWFu"}'
printf '%s\n' '{"event":"ack","cmd_id":2,"ok":true,"state":"on","device_id":"camera-1","device_name":"Studio Camera","span_start_ns":100,"already_on":false}'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":3,"ok":true,"state":"off"}'
while IFS= read -r line; do
  case "$line" in
    *'"cancel"'*) printf 'cancel\n' > '__DIR__/cancel' ;;
  esac
done
"#,
    );
    let artifact = helper.path("camera.mov");
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    worker.begin(&artifact).unwrap();
    let enabled = worker.enable("default").unwrap();
    assert_eq!(enabled.device_id, "camera-1");
    assert_eq!(enabled.device_name, "Studio Camera");
    assert_eq!(enabled.span_start_ns, 100);
    assert!(!enabled.already_on);
    assert!(worker.latest_frame().is_some());
    assert!(worker.is_on());
    std::fs::write(&artifact, b"partial").unwrap();
    let error = worker.disable().unwrap_err();
    assert_eq!(error.code(), CameraErrorCode::Protocol);
    assert!(!artifact.exists(), "malformed disable ack left artifact");
    assert!(
        !helper_alive(pid),
        "helper pid {pid} survived malformed ack"
    );
    assert!(helper.path("cancel").is_file());
    assert!(worker.latest_frame().is_none());
    assert!(!worker.is_on());
    assert!(worker.active_device().is_none());
}

#[cfg(unix)]
#[test]
fn disable_timeout_terminates_helper_and_removes_artifact() {
    let helper = SyntheticHelper::new("disable-timeout");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":1,"ok":true,"state":"recording_ready"}'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":2,"ok":true,"state":"on","device_id":"camera-1","device_name":"Studio Camera","span_start_ns":100,"already_on":false}'
IFS= read -r line || exit 0
while IFS= read -r line; do
  case "$line" in
    *'"cancel"'*) printf 'cancel\n' > '__DIR__/cancel' ;;
  esac
done
"#,
    );
    let artifact = helper.path("camera.mov");
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_millis(500),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    worker.begin(&artifact).unwrap();
    worker.enable("default").unwrap();
    std::fs::write(&artifact, b"partial").unwrap();
    let started = Instant::now();
    let error = worker.disable().unwrap_err();
    assert_eq!(error.code(), CameraErrorCode::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!artifact.exists(), "disable timeout left artifact");
    assert!(
        !helper_alive(pid),
        "helper pid {pid} survived disable timeout"
    );
    assert!(helper.path("cancel").is_file());
    assert!(worker.latest_frame().is_none());
    assert!(!worker.is_on());
    assert!(worker.active_device().is_none());
    assert_eq!(
        worker.disable().unwrap_err().code(),
        CameraErrorCode::Stopped
    );
}

#[cfg(unix)]
#[test]
fn definite_permission_error_keeps_helper_alive_until_drop() {
    let helper = SyntheticHelper::new("permission-denied");
    let script = helper.script(
        r#"#!/bin/sh
printf '%s\n' "$$" > '__DIR__/pid'
IFS= read -r line || exit 0
printf '%s\n' '{"event":"ack","cmd_id":1,"ok":false,"code":"permission_denied"}'
while IFS= read -r line; do :; done
"#,
    );
    let mut worker = CameraWorker::start_with_timeouts(
        &script,
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_millis(500),
    )
    .unwrap();
    let pid = worker.helper_pid().expect("helper pid");
    assert_eq!(helper.wait_pid(&helper.path("pid")), pid);
    let error = worker.enable("default").unwrap_err();
    assert_eq!(error.code(), CameraErrorCode::PermissionDenied);
    assert!(helper_alive(pid), "definite permission error killed helper");
    assert!(worker.latest_frame().is_none());
    assert!(!worker.is_on());
    drop(worker);
    assert!(!helper_alive(pid), "drop did not reap helper");
}
