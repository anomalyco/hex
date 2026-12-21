//! Explicit one-shot `camera-list` query (never prompts for permission).

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::drain_stderr;
use super::model::{CameraDevices, CameraError, CameraErrorCode};
use super::protocol::parse_listing;

const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const LIST_OUTPUT_CAP: u64 = 2 * 1024 * 1024;

pub(super) fn list_devices() -> Result<CameraDevices, CameraError> {
    let helper =
        crate::helper::path().map_err(|_| CameraError::new(CameraErrorCode::HelperUnavailable))?;
    let mut child = Command::new(helper)
        .arg("camera-list")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| CameraError::new(CameraErrorCode::HelperUnavailable))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CameraError::new(CameraErrorCode::HelperUnavailable));
    };
    let stderr = child.stderr.take();
    let out_reader = match thread::Builder::new()
        .name("hex-hud-camera-list".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let mut limited = stdout.take(LIST_OUTPUT_CAP);
            let _ = limited.read_to_end(&mut bytes);
            bytes
        }) {
        Ok(handle) => handle,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CameraError::new(CameraErrorCode::HelperUnavailable));
        }
    };
    let err_reader = stderr.and_then(|stderr| {
        thread::Builder::new()
            .name("hex-hud-camera-list-err".into())
            .spawn(move || drain_stderr(stderr))
            .ok()
    });
    let deadline = Instant::now() + LIST_TIMEOUT;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = out_reader.join().unwrap_or_default();
    if let Some(handle) = err_reader {
        let _ = handle.join();
    }
    if timed_out {
        return Err(CameraError::new(CameraErrorCode::Timeout));
    }
    match status {
        Some(status) if status.success() => parse_listing(&bytes),
        _ => Err(CameraError::new(CameraErrorCode::HelperUnavailable)),
    }
}
