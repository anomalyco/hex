use std::path::Path;

use scrawl_capture::capture::hud_camera::CameraTrack as WorkerCameraTrack;
use scrawl_capture::hud_fx::{CameraSpan as MetaSpan, CameraTrack as MetaTrack};

pub(super) fn validate_camera_track(
    bundle: &Path,
    stop_ns: u64,
    track: Option<WorkerCameraTrack>,
) -> Result<Option<MetaTrack>, ()> {
    let expected = bundle.join("camera.mov");
    let Some(track) = track else {
        let _ = std::fs::remove_file(&expected);
        return Ok(None);
    };
    let Some(path) = track.path.as_ref() else {
        let _ = std::fs::remove_file(&expected);
        return Ok(None);
    };
    if path != &expected {
        return Err(());
    }
    if !track.spans_are_valid() {
        return Err(());
    }
    let Some(first_host_ns) = track.first_host_ns else {
        return Err(());
    };
    let meta = std::fs::symlink_metadata(&expected).map_err(|_| ())?;
    if !meta.file_type().is_file() {
        return Err(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&expected, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| ())?;
    }
    if first_host_ns >= stop_ns {
        let _ = std::fs::remove_file(&expected);
        return Ok(None);
    }
    let spans: Vec<MetaSpan> = track
        .active_spans
        .iter()
        .filter_map(|span| {
            let start_ns = span.start_ns;
            let end_ns = span.end_ns.min(stop_ns);
            (start_ns < end_ns).then_some(MetaSpan { start_ns, end_ns })
        })
        .collect();
    if spans.is_empty() {
        let _ = std::fs::remove_file(&expected);
        return Ok(None);
    }
    Ok(Some(MetaTrack {
        start_ns: first_host_ns,
        spans,
    }))
}
